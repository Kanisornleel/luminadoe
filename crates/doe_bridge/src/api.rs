use doe_core::anova::{self, AnovaReport};
use doe_core::coding;
use doe_core::designs::{self, samples};
use doe_core::diagnostics;
use doe_core::error::{DoeError, DoeResult};
use doe_core::evaluation::{self, EvaluationRequest};
use doe_core::io::{csv, docx, dxpx, json, xlsx, zip};
use doe_core::io::json::{parse_json, JsonValue};
use doe_core::optimization::{self, NumericalOptRequest, OverlayRequest};
use doe_core::prediction::FittedResponseModel;
use doe_core::transform;
use doe_core::types::{AnalysisConfig, DesignTable, ModelTerm, SelectionCriterion, SelectionMethod, TransformSpec};

use crate::serialize::{
    analysis_config_from_json_flex, analysis_config_to_json, anova_report_to_json,
    augment_config_from_json, box_behnken_config_from_json, box_cox_result_to_json,
    ccd_config_from_json, confirmation_result_to_json, cube_plot_data_to_json,
    d_optimal_config_from_json, definitive_screening_config_from_json,
    desirability_grid_to_json, design_evaluation_report_to_json, design_table_from_json_flex,
    design_table_to_json, diagnostics_report_to_json, err_envelope, factor_defs_from_json,
    factor_goals_from_json, factor_values_from_json, factorial_effects_report_to_json,
    fit_summary_to_json, fractional_factorial_config_from_json, general_factorial_config_from_json,
    held_values_from_json, interaction_graph_to_json, model_order_from_str,
    model_reduction_result_to_json, model_term_to_json, model_terms_from_json,
    numerical_opt_result_to_json, obj, ok_envelope, one_factor_graph_to_json, opt_bool, opt_f64,
    opt_str, opt_str_some, opt_usize, opt_usize_vec, overlay_criteria_from_json,
    overlay_grid_result_to_json, perturbation_graph_to_json, plackett_burman_config_from_json,
    point_prediction_result_to_json, post_hoc_method_from_str, post_hoc_report_to_json,
    report_options_from_json, req_f64_vec, req_field, req_str, response_defs_from_json,
    response_goals_from_json, run_row_from_json, selection_criterion_from_str,
    selection_method_from_str, string_vec_json, surface_grid_data_to_json,
    transform_spec_from_json_flex, two_level_factorial_config_from_json,
};

/// Universal command dispatcher matching `docs/API_CONTRACT.md` (default mode `"bridge"`).
/// Returns a compact JSON envelope `{"ok":true,"data":...}` or `{"ok":false,"error":"..."}`.
pub fn dispatch_command(cmd: &str, body_json: &str) -> String {
    dispatch_command_with_mode(cmd, body_json, "bridge")
}

/// Universal command dispatcher allowing callers (e.g. `src-tauri`) to report `"tauri"`
/// in the `health` command response while sharing 100% identical logic.
pub fn dispatch_command_with_mode(cmd: &str, body_json: &str, mode: &str) -> String {
    let trimmed = body_json.trim();
    let req = if trimmed.is_empty() {
        JsonValue::Object(Vec::new())
    } else {
        match parse_json(trimmed) {
            Ok(v) => v,
            Err(e) => return err_envelope(&format!("Invalid JSON payload: {}", e)),
        }
    };

    if !req.is_null() && req.as_object().is_none() {
        return err_envelope("Request payload must be a JSON object");
    }

    match dispatch_inner(cmd.trim(), &req, mode) {
        Ok(data) => ok_envelope(data),
        Err(e) => err_envelope(&e.to_string()),
    }
}

fn dispatch_inner(cmd: &str, req: &JsonValue, mode: &str) -> DoeResult<JsonValue> {
    match cmd {
        "health" => handle_health(mode),
        "list_samples" => handle_list_samples(),
        "load_sample" => handle_load_sample(req),
        "generate_design" => handle_generate_design(req),
        "augment_design" => handle_augment_design(req),
        "generate_terms" => handle_generate_terms(req),
        "evaluate_design" => handle_evaluate_design(req),
        "fit_summary" => handle_fit_summary(req),
        "analyze_anova" => handle_analyze_anova(req),
        "factorial_effects" => handle_factorial_effects(req),
        "reduce_model" => handle_reduce_model(req),
        "post_hoc" => handle_post_hoc(req),
        "compute_box_cox" => handle_compute_box_cox(req),
        "compute_diagnostics" => handle_compute_diagnostics(req),
        "model_graphs" => handle_model_graphs(req),
        "point_prediction" => handle_point_prediction(req),
        "evaluate_confirmation" => handle_evaluate_confirmation(req),
        "numerical_optimization" => handle_numerical_optimization(req),
        "desirability_grid" => handle_desirability_grid(req),
        "overlay_grid" => handle_overlay_grid(req),
        "import_text" => handle_import_text(req),
        "export_text" => handle_export_text(req),
        "import_xlsx_base64" => handle_import_xlsx_base64(req),
        "export_binary_base64" => handle_export_binary_base64(req),
        other => Err(DoeError::InvalidInput(format!(
            "Unknown command '{}'",
            other
        ))),
    }
}

// ============================================================================
// 1. Health & Samples
// ============================================================================

fn handle_health(mode: &str) -> DoeResult<JsonValue> {
    Ok(obj(vec![
        ("engine", JsonValue::from("LuminaDOE doe_core")),
        ("version", JsonValue::from(env!("CARGO_PKG_VERSION"))),
        ("mode", JsonValue::from(mode)),
    ]))
}

struct SampleMeta {
    id: &'static str,
    title: &'static str,
    description_en: &'static str,
    description_th: &'static str,
    builder: fn() -> DesignTable,
}

const BUILTIN_SAMPLES: &[SampleMeta] = &[
    SampleMeta {
        id: "montgomery_ccd_chemical",
        title: "Montgomery Ex. 11.1 — Chemical Process CCD",
        description_en: "Classic 2-factor rotatable Central Composite Design (Time, Temperature; alpha = sqrt(2), 5 center points, 13 runs) with 3 responses (Yield, Viscosity, Molecular Weight) ideal for RSM & multi-response desirability optimization.",
        description_th: "การออกแบบ Central Composite Design 2 ปัจจัย (เวลา, อุณหภูมิ; alpha = sqrt(2), 5 จุดศูนย์กลาง, 13 การทดลอง) พร้อม 3 ผลตอบสนอง (Yield, Viscosity, Molecular Weight) สำหรับ RSM และการหาค่าเหมาะที่สุดแบบหลายผลตอบสนอง",
        builder: samples::montgomery_ccd_chemical,
    },
    SampleMeta {
        id: "montgomery_2k_filtration",
        title: "Montgomery Ex. 6.2 — Filtration Rate 2⁴ Factorial",
        description_en: "Unreplicated 2⁴ full factorial (16 runs) studying Temperature, Pressure, Concentration, and Stirring Rate on Filtration Rate. Ideal for Half-Normal, Pareto (Lenth PSE), and model selection.",
        description_th: "การออกแบบแฟกทอเรียล 2⁴ แบบไม่ทำซ้ำ (16 การทดลอง) ศึกษาอุณหภูมิ ความดัน ความเข้มข้น และอัตราการกวนต่ออัตราการกรอง เหมาะสำหรับกราฟ Half-Normal, Pareto (Lenth PSE) และการคัดเลือกตัวแปร",
        builder: samples::montgomery_2k_filtration,
    },
    SampleMeta {
        id: "montgomery_2k_center_yield",
        title: "Montgomery 2² + 5 Center Points — Curvature Test",
        description_en: "2² factorial with 5 center points (9 runs) demonstrating strong statistically significant curvature (F ≈ 201.1) signaling the need to augment to an RSM design.",
        description_th: "การออกแบบแฟกทอเรียล 2² พร้อม 5 จุดศูนย์กลาง (9 การทดลอง) แสดงความโค้ง (Curvature) ที่มีนัยสำคัญทางสถิติสูง (F ≈ 201.1) บ่งชี้ว่าควรขยายเป็นแบบจำลอง RSM",
        builder: samples::montgomery_2k_center_yield,
    },
    SampleMeta {
        id: "one_way_etch_rate",
        title: "Montgomery Ex. 3.1 — Plasma Etch Rate (One-Way ANOVA)",
        description_en: "Single categoric factor (RF Power: 160, 180, 200, 220 W) with 5 replicates (20 runs) measuring Etch Rate. Classic benchmark for One-Way ANOVA, Tukey HSD, Fisher LSD, and Compact Letter Display.",
        description_th: "ปัจจัยเชิงกลุ่ม 1 ปัจจัย (กำลังไฟฟ้า RF: 160, 180, 200, 220 W) ทำซ้ำ 5 ครั้ง (20 การทดลอง) วัดอัตราการกัดกร่อน เหมาะสำหรับ One-Way ANOVA และการเปรียบเทียบพหุคูณ Tukey HSD / Fisher LSD",
        builder: samples::one_way_etch_rate,
    },
    SampleMeta {
        id: "box_behnken_3factor",
        title: "3-Factor Box-Behnken — Chemical Conversion RSM",
        description_en: "3-factor Box-Behnken Design (Temperature, Reaction Time, Catalyst Loading; 12 edge + 3 center = 15 runs) with a smooth concave quadratic peak near 75.3 °C, 35.4 min, 1.61 wt%.",
        description_th: "การออกแบบ Box-Behnken 3 ปัจจัย (อุณหภูมิ, เวลาทำปฏิกิริยา, ตัวเร่งปฏิกิริยา; 12 จุดขอบ + 3 จุดศูนย์กลาง = 15 การทดลอง) สำหรับการวิเคราะห์พื้นผิวตอบสนองแบบกำลังสอง",
        builder: samples::box_behnken_3factor,
    },
    SampleMeta {
        id: "dsd_bioprocess_screening",
        title: "5-Factor Bioprocess Titer — Definitive Screening (DSD)",
        description_en: "5-factor Definitive Screening Design (pH, Temp, Agitation, Feed Rate, Inoculum; 12 foldover + 3 center = 15 runs) measuring Titer (g/L). Demonstrates simultaneous screening of linear (A, B), interaction (AB), and quadratic (B²) effects in only 15 runs.",
        description_th: "การออกแบบ Definitive Screening Design 5 ปัจจัย (pH, อุณหภูมิ, อัตราการกวน, อัตราการป้อน, หัวเชื้อ; 12 จุดพับ + 3 จุดศูนย์กลาง = 15 การทดลอง) วัดค่า Titer (g/L) แสดงการคัดกรองอิทธิพลเชิงเส้น (A, B) อันตรกิริยา (AB) และกำลังสอง (B²) พร้อมกันใน 15 การทดลอง",
        builder: samples::dsd_bioprocess_screening,
    },
];

fn handle_list_samples() -> DoeResult<JsonValue> {
    let mut items = Vec::with_capacity(BUILTIN_SAMPLES.len());
    for meta in BUILTIN_SAMPLES {
        let tbl = (meta.builder)();
        items.push(obj(vec![
            ("id", JsonValue::from(meta.id)),
            ("title", JsonValue::from(meta.title)),
            ("kind", JsonValue::from(tbl.kind.as_str())),
            ("factors", JsonValue::from(tbl.factors.len())),
            ("runs", JsonValue::from(tbl.rows.len())),
            ("responses", JsonValue::from(tbl.responses.len())),
            ("description_en", JsonValue::from(meta.description_en)),
            ("description_th", JsonValue::from(meta.description_th)),
        ]));
    }
    Ok(JsonValue::Array(items))
}

fn handle_load_sample(req: &JsonValue) -> DoeResult<JsonValue> {
    let sample_id = req
        .get("sample_id")
        .or_else(|| req.get("id"))
        .and_then(|v| v.as_str())
        .ok_or_else(|| {
            DoeError::ParseError("Missing required string field 'sample_id' in load_sample".into())
        })?;

    for meta in BUILTIN_SAMPLES {
        if meta.id == sample_id {
            let table = (meta.builder)();
            return Ok(design_table_to_json(&table));
        }
    }

    Err(DoeError::InvalidInput(format!(
        "Unknown sample_id '{}'. Available: montgomery_ccd_chemical, montgomery_2k_filtration, montgomery_2k_center_yield, one_way_etch_rate, box_behnken_3factor, dsd_bioprocess_screening",
        sample_id
    )))
}

// ============================================================================
// 2. Design Generation, Augmentation & Term Generation
// ============================================================================

fn handle_generate_design(req: &JsonValue) -> DoeResult<JsonValue> {
    let kind = req_str(req, "kind", "generate_design")?;
    let params = req
        .get("params")
        .filter(|v| !v.is_null())
        .unwrap_or(req);

    let table = match kind {
        "TwoLevelFactorial" | "two_level_factorial" => {
            let cfg = two_level_factorial_config_from_json(params)?;
            designs::generate_two_level_factorial(&cfg)?
        }
        "FractionalFactorial" | "fractional_factorial" => {
            let cfg = fractional_factorial_config_from_json(params)?;
            designs::generate_fractional_factorial(&cfg)?
        }
        "PlackettBurman" | "plackett_burman" => {
            let cfg = plackett_burman_config_from_json(params)?;
            designs::generate_plackett_burman(&cfg)?
        }
        "GeneralFactorial" | "general_factorial" => {
            let cfg = general_factorial_config_from_json(params)?;
            designs::generate_general_factorial(&cfg)?
        }
        "CentralComposite" | "central_composite" | "CCD" => {
            let cfg = ccd_config_from_json(params)?;
            designs::generate_ccd(&cfg)?
        }
        "BoxBehnken" | "box_behnken" | "BBD" => {
            let cfg = box_behnken_config_from_json(params)?;
            designs::generate_box_behnken(&cfg)?
        }
        "DefinitiveScreening" | "definitive_screening" | "DSD" | "dsd" => {
            let cfg = definitive_screening_config_from_json(params)?;
            designs::generate_definitive_screening(&cfg)?
        }
        "DOptimal" | "d_optimal" | "d-optimal" => {
            let cfg = d_optimal_config_from_json(params)?;
            designs::generate_d_optimal(&cfg)?
        }
        "HistoricalData" | "historical_data" => {
            let ctx = "HistoricalData params";
            let name = opt_str(params, "name", "Historical Data")?;
            let notes = opt_str(params, "notes", "")?;
            let factors = factor_defs_from_json(req_field(params, "factors", ctx)?, ctx)?;
            let responses = response_defs_from_json(params.get("responses"), ctx)?;
            let raw_rows = req_field(params, "rows", ctx)?.as_array().ok_or_else(|| {
                DoeError::ParseError("'rows' in HistoricalData params must be an array".into())
            })?;
            let mut rows = Vec::with_capacity(raw_rows.len());
            for (i, row_val) in raw_rows.iter().enumerate() {
                rows.push(run_row_from_json(row_val, i, &factors, responses.len())?);
            }
            designs::generate_historical_data(name, factors, responses, rows, notes)?
        }
        other => {
            return Err(DoeError::InvalidInput(format!(
                "Unsupported design kind '{}'",
                other
            )));
        }
    };

    Ok(design_table_to_json(&table))
}

fn handle_augment_design(req: &JsonValue) -> DoeResult<JsonValue> {
    let ctx = "augment_design";
    let table = design_table_from_json_flex(req_field(req, "table", ctx)?)?;
    let cfg = augment_config_from_json(req)?;
    let augmented = designs::augment_design(&table, &cfg)?;
    Ok(design_table_to_json(&augmented))
}

fn handle_generate_terms(req: &JsonValue) -> DoeResult<JsonValue> {
    let ctx = "generate_terms";
    let factors = if let Some(fval) = req.get("factors").filter(|v| !v.is_null()) {
        factor_defs_from_json(fval, ctx)?
    } else if let Some(tval) = req.get("table").filter(|v| !v.is_null()) {
        design_table_from_json_flex(tval)?.factors
    } else {
        return Err(DoeError::ParseError(
            "Missing required field 'factors' in generate_terms".into(),
        ));
    };

    let order = model_order_from_str(req_str(req, "order", ctx)?)?;
    let terms = coding::generate_terms_for_order(&factors, order);
    let labels: Vec<String> = terms.iter().map(|t| t.label(&factors)).collect();

    Ok(obj(vec![
        (
            "terms",
            JsonValue::Array(terms.iter().map(model_term_to_json).collect()),
        ),
        ("labels", string_vec_json(&labels)),
    ]))
}

// ============================================================================
// 3. Pre-Experiment Design Evaluation
// ============================================================================

fn handle_evaluate_design(req: &JsonValue) -> DoeResult<JsonValue> {
    let ctx = "evaluate_design";
    let table = design_table_from_json_flex(req_field(req, "table", ctx)?)?;
    let terms = match req.get("terms") {
        None | Some(JsonValue::Null) => Vec::new(),
        Some(v) => model_terms_from_json(v, ctx)?,
    };
    let include_blocks = opt_bool(req, "include_blocks", true)?;
    let alpha = opt_f64(req, "alpha", 0.05)?;
    let signal_to_noise = opt_f64(req, "signal_to_noise", 2.0)?;
    let fds_samples = opt_usize(req, "fds_samples", 1500)?;
    let se_grid_resolution = opt_usize(req, "se_grid_resolution", 25)?;
    let se_grid_factors = match req.get("se_grid_factors") {
        None | Some(JsonValue::Null) => None,
        Some(v) => {
            let arr = v.as_array().ok_or_else(|| {
                DoeError::ParseError("'se_grid_factors' must be [factor_x, factor_y] or null".into())
            })?;
            if arr.len() != 2 {
                return Err(DoeError::ParseError(
                    "'se_grid_factors' must contain exactly 2 factor indices".into(),
                ));
            }
            let fx = arr[0].as_usize().ok_or_else(|| {
                DoeError::ParseError("se_grid_factors[0] must be a non-negative integer".into())
            })?;
            let fy = arr[1].as_usize().ok_or_else(|| {
                DoeError::ParseError("se_grid_factors[1] must be a non-negative integer".into())
            })?;
            Some((fx, fy))
        }
    };
    let held_values = match req.get("held_values") {
        None | Some(JsonValue::Null) => Vec::new(),
        Some(v) => {
            let arr = v.as_array().ok_or_else(|| {
                DoeError::ParseError("'held_values' must be an array".into())
            })?;
            if arr.is_empty() {
                Vec::new()
            } else {
                held_values_from_json(Some(v), &table.factors, "held_values")?
            }
        }
    };

    let eval_req = EvaluationRequest {
        terms,
        include_blocks,
        alpha,
        signal_to_noise,
        fds_samples,
        se_grid_factors,
        se_grid_resolution,
        held_values,
    };
    let report = evaluation::evaluate_design(&table, &eval_req)?;
    Ok(design_evaluation_report_to_json(&report))
}

// ============================================================================
// 4. Fit Summary, ANOVA, Factorial Effects, Reduction, Post-Hoc
// ============================================================================

fn handle_fit_summary(req: &JsonValue) -> DoeResult<JsonValue> {
    let ctx = "fit_summary";
    let table = design_table_from_json_flex(req_field(req, "table", ctx)?)?;
    let response_index = opt_usize(req, "response_index", 0)?;
    let transform = match req.get("transform") {
        None | Some(JsonValue::Null) => TransformSpec::None,
        Some(v) => transform_spec_from_json_flex(v)?,
    };
    let include_blocks = opt_bool(req, "include_blocks", true)?;

    let summary = anova::compute_fit_summary(&table, response_index, transform, include_blocks)?;
    Ok(fit_summary_to_json(&summary))
}

fn handle_analyze_anova(req: &JsonValue) -> DoeResult<JsonValue> {
    let ctx = "analyze_anova";
    let table = design_table_from_json_flex(req_field(req, "table", ctx)?)?;
    let config = analysis_config_from_json_flex(req_field(req, "config", ctx)?)?;

    let report = anova::analyze_anova(&table, &config)?;
    Ok(anova_report_to_json(&report))
}

fn handle_factorial_effects(req: &JsonValue) -> DoeResult<JsonValue> {
    let ctx = "factorial_effects";
    let table = design_table_from_json_flex(req_field(req, "table", ctx)?)?;
    let response_index = opt_usize(req, "response_index", 0)?;
    let transform = match req.get("transform") {
        None | Some(JsonValue::Null) => TransformSpec::None,
        Some(v) => transform_spec_from_json_flex(v)?,
    };
    let include_blocks = opt_bool(req, "include_blocks", true)?;
    let alpha = opt_f64(req, "alpha", 0.05)?;

    let candidate_terms: Vec<ModelTerm> = match req.get("candidate_terms") {
        Some(v) if !v.is_null() => model_terms_from_json(v, ctx)?,
        _ => {
            let max_order = opt_usize(req, "max_order", 4)?;
            if max_order == 0 {
                Vec::new()
            } else {
                anova::generate_factorial_terms(&table.factors, max_order)
            }
        }
    };

    let report = anova::compute_factorial_effects(
        &table,
        response_index,
        transform,
        &candidate_terms,
        include_blocks,
        alpha,
    )?;
    Ok(factorial_effects_report_to_json(&report))
}

fn handle_reduce_model(req: &JsonValue) -> DoeResult<JsonValue> {
    let ctx = "reduce_model";
    let table = design_table_from_json_flex(req_field(req, "table", ctx)?)?;
    let base_config = analysis_config_from_json_flex(req_field(req, "base_config", ctx)?)?;
    let candidate_terms = match req.get("candidate_terms") {
        None | Some(JsonValue::Null) => base_config.terms.clone(),
        Some(v) => {
            let parsed = model_terms_from_json(v, ctx)?;
            if parsed.is_empty() {
                base_config.terms.clone()
            } else {
                parsed
            }
        }
    };
    let method = match req.get("method") {
        None | Some(JsonValue::Null) => SelectionMethod::Backward,
        Some(v) => {
            let s = v.as_str().ok_or_else(|| {
                DoeError::ParseError("'method' in reduce_model must be a string".into())
            })?;
            selection_method_from_str(s)?
        }
    };
    let criterion = match req.get("criterion") {
        None | Some(JsonValue::Null) => SelectionCriterion::PValue,
        Some(v) => {
            let s = v.as_str().ok_or_else(|| {
                DoeError::ParseError("'criterion' in reduce_model must be a string".into())
            })?;
            selection_criterion_from_str(s)?
        }
    };
    let p_enter = opt_f64(req, "p_enter", 0.05)?;
    let p_remove = opt_f64(req, "p_remove", 0.10)?;
    let maintain_hierarchy = opt_bool(req, "maintain_hierarchy", true)?;

    let res = anova::reduce_model(
        &table,
        &base_config,
        &candidate_terms,
        method,
        criterion,
        p_enter,
        p_remove,
        maintain_hierarchy,
    )?;
    Ok(model_reduction_result_to_json(&res))
}

fn handle_post_hoc(req: &JsonValue) -> DoeResult<JsonValue> {
    let ctx = "post_hoc";
    let table = design_table_from_json_flex(req_field(req, "table", ctx)?)?;
    let config = analysis_config_from_json_flex(req_field(req, "config", ctx)?)?;
    let factor_index = opt_usize(req, "factor_index", 0)?;
    let method_str = opt_str(req, "method", "TukeyHsd")?;
    let method = post_hoc_method_from_str(&method_str)?;
    let control_level = opt_str_some(req, "control_level")?.filter(|s| !s.trim().is_empty());

    let report = anova::compute_post_hoc_with_control(
        &table,
        &config,
        factor_index,
        method,
        control_level.as_deref(),
    )?;
    Ok(post_hoc_report_to_json(&report))
}

// ============================================================================
// 5. Box-Cox & Diagnostics
// ============================================================================

fn transform_default_k(spec: TransformSpec) -> f64 {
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

fn handle_compute_box_cox(req: &JsonValue) -> DoeResult<JsonValue> {
    let ctx = "compute_box_cox";
    let table = design_table_from_json_flex(req_field(req, "table", ctx)?)?;
    let config = analysis_config_from_json_flex(req_field(req, "config", ctx)?)?;
    if config.response_index >= table.responses.len() {
        return Err(DoeError::InvalidInput(format!(
            "response_index {} out of range ({} responses)",
            config.response_index,
            table.responses.len()
        )));
    }
    let default_k = transform_default_k(config.transform);
    let constant_k = opt_f64(req, "constant_k", default_k)?;

    let enc = coding::build_design_matrix(
        &table,
        &config.terms,
        Some(config.response_index),
        config.include_blocks,
        config.include_curvature,
    )?;

    let mut raw_y = Vec::with_capacity(enc.active_row_indices.len());
    for &ridx in &enc.active_row_indices {
        let y = table.rows[ridx]
            .responses
            .get(config.response_index)
            .copied()
            .flatten()
            .ok_or_else(|| {
                DoeError::InsufficientData("Missing response in active row".into())
            })?;
        raw_y.push(y);
    }

    let bc = transform::compute_box_cox(&enc.x, &raw_y, config.transform, constant_k)?;
    Ok(box_cox_result_to_json(&bc))
}

fn handle_compute_diagnostics(req: &JsonValue) -> DoeResult<JsonValue> {
    let ctx = "compute_diagnostics";
    let table = design_table_from_json_flex(req_field(req, "table", ctx)?)?;
    let config = analysis_config_from_json_flex(req_field(req, "config", ctx)?)?;

    let report = diagnostics::compute_diagnostics(&table, &config)?;
    Ok(diagnostics_report_to_json(&report))
}

// ============================================================================
// 6. Model Graphs, Point Prediction & Confirmation
// ============================================================================

fn handle_model_graphs(req: &JsonValue) -> DoeResult<JsonValue> {
    let ctx = "model_graphs";
    let table = design_table_from_json_flex(req_field(req, "table", ctx)?)?;
    let config = analysis_config_from_json_flex(req_field(req, "config", ctx)?)?;
    let graph_type = req_str(req, "graph_type", ctx)?;

    let model = FittedResponseModel::fit(&table, &config)?;
    let held_values = held_values_from_json(req.get("held_values"), &table.factors, "held_values")?;
    let resolution = opt_usize(req, "resolution", 35)?;
    let alpha = opt_f64(req, "alpha", config.alpha)?;

    match graph_type {
        "OneFactor" | "one_factor" => {
            let factor_x = opt_usize(req, "factor_x", 0)?;
            let graph = model.one_factor_curve(factor_x, &held_values, resolution, alpha)?;
            Ok(one_factor_graph_to_json(&graph))
        }
        "Interaction" | "interaction" => {
            let factor_x = opt_usize(req, "factor_x", 0)?;
            let factor_trace = if req.get("factor_trace").is_some() {
                opt_usize(req, "factor_trace", 1)?
            } else {
                opt_usize(req, "factor_y", 1)?
            };
            let graph =
                model.interaction_graph(factor_x, factor_trace, &held_values, resolution, alpha)?;
            Ok(interaction_graph_to_json(&graph))
        }
        "Perturbation" | "perturbation" => {
            let graph = model.perturbation_graph(&held_values, resolution)?;
            Ok(perturbation_graph_to_json(&graph))
        }
        "Cube" | "cube" => {
            let fx = opt_usize(req, "factor_x", 0)?;
            let fy = opt_usize(req, "factor_y", 1)?;
            let fz = opt_usize(req, "factor_z", 2)?;
            let cube = model.cube_plot([fx, fy, fz], &held_values)?;
            Ok(cube_plot_data_to_json(&cube))
        }
        "Surface" | "surface" | "Contour" | "contour" => {
            let fx = opt_usize(req, "factor_x", 0)?;
            let fy = opt_usize(req, "factor_y", 1)?;
            let res_x = opt_usize(req, "res_x", resolution)?;
            let res_y = opt_usize(req, "res_y", resolution)?;
            let grid = model.surface_grid(fx, fy, &held_values, res_x, res_y)?;
            Ok(surface_grid_data_to_json(&grid))
        }
        other => Err(DoeError::InvalidInput(format!(
            "Unsupported graph_type '{}'. Expected OneFactor, Interaction, Perturbation, Cube, or Surface",
            other
        ))),
    }
}

fn handle_point_prediction(req: &JsonValue) -> DoeResult<JsonValue> {
    let ctx = "point_prediction";
    let table = design_table_from_json_flex(req_field(req, "table", ctx)?)?;
    let config = analysis_config_from_json_flex(req_field(req, "config", ctx)?)?;
    let model = FittedResponseModel::fit(&table, &config)?;

    let factor_values = match req.get("factor_values") {
        None | Some(JsonValue::Null) => model.default_held_values(),
        Some(v) => {
            if v.as_array().map(|a| a.is_empty()).unwrap_or(false) {
                model.default_held_values()
            } else {
                factor_values_from_json(v, &table.factors, "factor_values")?
            }
        }
    };
    let n_confirm = opt_usize(req, "n_confirm", 1)?;
    let alpha = opt_f64(req, "alpha", config.alpha)?;
    let ti_proportion = opt_f64(req, "ti_proportion", 0.99)?;

    let res = model.point_prediction(&factor_values, n_confirm, alpha, ti_proportion)?;
    Ok(point_prediction_result_to_json(&res))
}

fn handle_evaluate_confirmation(req: &JsonValue) -> DoeResult<JsonValue> {
    let ctx = "evaluate_confirmation";
    let table = design_table_from_json_flex(req_field(req, "table", ctx)?)?;
    let config = analysis_config_from_json_flex(req_field(req, "config", ctx)?)?;
    let model = FittedResponseModel::fit(&table, &config)?;

    let factor_values = match req.get("factor_values") {
        None | Some(JsonValue::Null) => model.default_held_values(),
        Some(v) => {
            if v.as_array().map(|a| a.is_empty()).unwrap_or(false) {
                model.default_held_values()
            } else {
                factor_values_from_json(v, &table.factors, "factor_values")?
            }
        }
    };
    let observed_runs = req_f64_vec(req, "observed_runs", ctx)?;
    let alpha = opt_f64(req, "alpha", config.alpha)?;

    let res = model.evaluate_confirmation(&factor_values, &observed_runs, alpha)?;
    Ok(confirmation_result_to_json(&res))
}

// ============================================================================
// 7. Multi-Response Optimization & Overlay
// ============================================================================

fn fit_models_from_configs(
    table: &DesignTable,
    configs_val: &JsonValue,
    ctx: &str,
) -> DoeResult<Vec<FittedResponseModel>> {
    let arr = configs_val
        .as_array()
        .ok_or_else(|| DoeError::ParseError(format!("'configs' in {} must be an array", ctx)))?;
    if arr.is_empty() {
        return Err(DoeError::InvalidInput(format!(
            "'configs' in {} must contain at least one AnalysisConfig",
            ctx
        )));
    }
    let mut models = Vec::with_capacity(arr.len());
    for cfg_val in arr {
        let cfg = analysis_config_from_json_flex(cfg_val)?;
        models.push(FittedResponseModel::fit(table, &cfg)?);
    }
    Ok(models)
}

fn handle_numerical_optimization(req: &JsonValue) -> DoeResult<JsonValue> {
    let ctx = "numerical_optimization";
    let table = design_table_from_json_flex(req_field(req, "table", ctx)?)?;
    let models = fit_models_from_configs(&table, req_field(req, "configs", ctx)?, ctx)?;
    let factor_goals = factor_goals_from_json(req.get("factor_goals"), &table.factors)?;
    let response_goals = response_goals_from_json(req.get("response_goals"))?;

    let opt_req = NumericalOptRequest {
        factor_goals,
        response_goals,
        num_starts: opt_usize(req, "num_starts", 40)?,
        max_solutions: opt_usize(req, "max_solutions", 20)?,
        max_iter: opt_usize(req, "max_iter", 500)?,
        tol: opt_f64(req, "tol", 1e-8)?,
    };

    let result = optimization::run_numerical_optimization(&models, &opt_req)?;
    Ok(numerical_opt_result_to_json(&result))
}

fn handle_desirability_grid(req: &JsonValue) -> DoeResult<JsonValue> {
    let ctx = "desirability_grid";
    let table = design_table_from_json_flex(req_field(req, "table", ctx)?)?;
    let models = fit_models_from_configs(&table, req_field(req, "configs", ctx)?, ctx)?;
    let factor_goals = factor_goals_from_json(req.get("factor_goals"), &table.factors)?;
    let response_goals = response_goals_from_json(req.get("response_goals"))?;

    let opt_req = NumericalOptRequest {
        factor_goals,
        response_goals,
        num_starts: opt_usize(req, "num_starts", 40)?,
        max_solutions: opt_usize(req, "max_solutions", 20)?,
        max_iter: opt_usize(req, "max_iter", 500)?,
        tol: opt_f64(req, "tol", 1e-8)?,
    };

    let factor_x = opt_usize(req, "factor_x", 0)?;
    let factor_y = opt_usize(req, "factor_y", 1)?;
    let held_values = held_values_from_json(req.get("held_values"), &table.factors, "held_values")?;
    let res_x = opt_usize(req, "res_x", 35)?;
    let res_y = opt_usize(req, "res_y", 35)?;

    let grid = optimization::desirability_surface_grid(
        &models,
        &opt_req,
        factor_x,
        factor_y,
        &held_values,
        res_x,
        res_y,
    )?;
    Ok(desirability_grid_to_json(&grid))
}

fn handle_overlay_grid(req: &JsonValue) -> DoeResult<JsonValue> {
    let ctx = "overlay_grid";
    let table = design_table_from_json_flex(req_field(req, "table", ctx)?)?;
    let models = fit_models_from_configs(&table, req_field(req, "configs", ctx)?, ctx)?;
    let criteria = overlay_criteria_from_json(req_field(req, "criteria", ctx)?)?;
    let factor_x = opt_usize(req, "factor_x", 0)?;
    let factor_y = opt_usize(req, "factor_y", 1)?;
    let held_values = held_values_from_json(req.get("held_values"), &table.factors, "held_values")?;
    let res_x = opt_usize(req, "res_x", 41)?;
    let res_y = opt_usize(req, "res_y", 41)?;

    let overlay_req = OverlayRequest {
        factor_x,
        factor_y,
        held_values,
        res_x,
        res_y,
        criteria,
    };

    let grid = optimization::compute_overlay_grid(&models, &overlay_req)?;
    Ok(overlay_grid_result_to_json(&grid))
}

// ============================================================================
// 8. Text & Binary Import / Export
// ============================================================================

fn parse_optional_analyses(req: &JsonValue) -> DoeResult<Vec<AnalysisConfig>> {
    match req.get("analyses") {
        None | Some(JsonValue::Null) => Ok(Vec::new()),
        Some(v) => {
            let arr = v
                .as_array()
                .ok_or_else(|| DoeError::ParseError("'analyses' must be an array".into()))?;
            arr.iter().map(analysis_config_from_json_flex).collect()
        }
    }
}

fn sanitize_filename_stem(name: &str) -> String {
    let mut out = String::with_capacity(name.len());
    let mut prev_underscore = false;
    for ch in name.chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch.to_ascii_lowercase());
            prev_underscore = false;
        } else if !prev_underscore && !out.is_empty() {
            out.push('_');
            prev_underscore = true;
        }
    }
    let trimmed = out.trim_matches('_').to_string();
    if trimmed.is_empty() {
        "luminadoe_design".to_string()
    } else {
        trimmed
    }
}

fn handle_import_text(req: &JsonValue) -> DoeResult<JsonValue> {
    let ctx = "import_text";
    let format = req_str(req, "format", ctx)?.to_ascii_lowercase();
    let content = req_str(req, "content", ctx)?;
    let name = opt_str(req, "name", "Imported Design")?;

    let (design, analyses): (DesignTable, Vec<AnalysisConfig>) = match format.as_str() {
        "doex" | "json" => {
            let proj = json::load_doex_string(content)?;
            (proj.design, proj.analyses)
        }
        "csv" | "tsv" => {
            let explicit_cols = opt_usize_vec(req, "response_cols")?;
            let resp_cols = match explicit_cols {
                Some(cols) if !cols.is_empty() => cols,
                _ => {
                    let delim = if format == "tsv" {
                        '\t'
                    } else {
                        csv::detect_delimiter(content)
                    };
                    let parsed = csv::parse_delimited(content, delim);
                    let num_cols = parsed
                        .iter()
                        .find(|r| r.iter().any(|c| !c.trim().is_empty()))
                        .map(|r| r.len())
                        .unwrap_or(0);
                    let num_responses = opt_usize(req, "num_responses", 1)?;
                    if num_cols <= 1 || num_responses == 0 {
                        Vec::new()
                    } else {
                        let nr = num_responses.min(num_cols - 1);
                        ((num_cols - nr)..num_cols).collect()
                    }
                }
            };
            let tbl = if format == "tsv" {
                csv::design_table_from_delimited_with_sep(content, '\t', &name, &resp_cols)?
            } else {
                csv::design_table_from_delimited(content, &name, &resp_cols)?
            };
            (tbl, Vec::new())
        }
        "exported_csv" => {
            let num_responses = opt_usize(req, "num_responses", 1)?;
            let tbl = csv::design_table_from_exported_csv(content, &name, num_responses)?;
            (tbl, Vec::new())
        }
        "dxpx" | "xml" => {
            let tbl = dxpx::import_dxpx(content)?;
            (tbl, Vec::new())
        }
        other => {
            return Err(DoeError::InvalidInput(format!(
                "Unsupported import_text format '{}'. Expected doex, csv, exported_csv, or dxpx",
                other
            )));
        }
    };

    Ok(obj(vec![
        ("design", design_table_to_json(&design)),
        (
            "analyses",
            JsonValue::Array(analyses.iter().map(analysis_config_to_json).collect()),
        ),
    ]))
}

fn handle_export_text(req: &JsonValue) -> DoeResult<JsonValue> {
    let ctx = "export_text";
    let format = req_str(req, "format", ctx)?.to_ascii_lowercase();
    let table = design_table_from_json_flex(req_field(req, "table", ctx)?)?;
    let analyses = parse_optional_analyses(req)?;
    let lang = opt_str(req, "lang", "en")?.to_ascii_lowercase();
    let stem = sanitize_filename_stem(&table.name);

    let (filename, mime, content) = match format.as_str() {
        "doex" => (
            format!("{}.doex", stem),
            "application/json; charset=utf-8",
            json::save_doex_string(&table, &analyses),
        ),
        "csv" => (
            format!("{}.csv", stem),
            "text/csv; charset=utf-8",
            csv::design_table_to_csv(&table, ','),
        ),
        "tsv" => (
            format!("{}.tsv", stem),
            "text/tab-separated-values; charset=utf-8",
            csv::design_table_to_csv(&table, '\t'),
        ),
        "html_report" | "html" => {
            let reports: Vec<AnovaReport> = analyses
                .iter()
                .filter_map(|cfg| anova::analyze_anova(&table, cfg).ok())
                .collect();
            let report_lang = if lang == "th" {
                docx::ReportLanguage::Th
            } else {
                docx::ReportLanguage::En
            };
            let report_options = report_options_from_json(req.get("report_options"))?;
            let html = docx::generate_html_report_with_options(
                &table,
                &reports,
                report_lang,
                &report_options,
            );
            (
                format!("{}_report.html", stem),
                "text/html; charset=utf-8",
                html,
            )
        }
        other => {
            return Err(DoeError::InvalidInput(format!(
                "Unsupported export_text format '{}'. Expected doex, csv, tsv, or html_report",
                other
            )));
        }
    };

    Ok(obj(vec![
        ("filename", JsonValue::from(filename)),
        ("mime", JsonValue::from(mime)),
        ("content", JsonValue::from(content)),
    ]))
}

fn handle_import_xlsx_base64(req: &JsonValue) -> DoeResult<JsonValue> {
    let ctx = "import_xlsx_base64";
    let b64 = req_str(req, "base64", ctx)?;
    let name = opt_str(req, "name", "Imported Excel Design")?;
    let response_cols = opt_usize_vec(req, "response_cols")?;

    if b64.trim().is_empty() {
        return Err(DoeError::InvalidInput(
            "Field 'base64' in import_xlsx_base64 cannot be empty".into(),
        ));
    }

    let bytes = zip::base64_decode(b64)?;
    let preview = xlsx::inspect_xlsx(&bytes)?;
    let design = xlsx::import_design_from_xlsx(&bytes, &name, response_cols.as_deref())?;
    let preview_rows = JsonValue::Array(
        preview
            .rows
            .iter()
            .take(25)
            .map(|row| string_vec_json(row))
            .collect(),
    );
    Ok(obj(vec![
        ("design", design_table_to_json(&design)),
        ("headers", string_vec_json(&preview.headers)),
        ("preview_rows", preview_rows),
    ]))
}

fn handle_export_binary_base64(req: &JsonValue) -> DoeResult<JsonValue> {
    let ctx = "export_binary_base64";
    let format = req_str(req, "format", ctx)?.to_ascii_lowercase();
    let table = design_table_from_json_flex(req_field(req, "table", ctx)?)?;
    let analyses = parse_optional_analyses(req)?;
    let lang = opt_str(req, "lang", "en")?.to_ascii_lowercase();
    let stem = sanitize_filename_stem(&table.name);
    let reports: Vec<AnovaReport> = analyses
        .iter()
        .filter_map(|cfg| anova::analyze_anova(&table, cfg).ok())
        .collect();

    match format.as_str() {
        "xlsx" => {
            let bytes = xlsx::export_design_to_xlsx(&table, &reports)?;
            let b64 = zip::base64_encode(&bytes);
            Ok(obj(vec![
                ("filename", JsonValue::from(format!("{}.xlsx", stem))),
                (
                    "mime",
                    JsonValue::from(
                        "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
                    ),
                ),
                ("base64", JsonValue::from(b64)),
            ]))
        }
        "docx" => {
            let report_lang = if lang == "th" {
                docx::ReportLanguage::Th
            } else {
                docx::ReportLanguage::En
            };
            let report_options = report_options_from_json(req.get("report_options"))?;
            let bytes = docx::generate_docx_report_with_options(
                &table,
                &reports,
                report_lang,
                &report_options,
            )?;
            let b64 = zip::base64_encode(&bytes);
            Ok(obj(vec![
                ("filename", JsonValue::from(format!("{}_report.docx", stem))),
                (
                    "mime",
                    JsonValue::from(
                        "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
                    ),
                ),
                ("base64", JsonValue::from(b64)),
            ]))
        }
        other => Err(DoeError::InvalidInput(format!(
            "Unsupported export_binary_base64 format '{}'. Expected xlsx or docx",
            other
        ))),
    }
}

// ============================================================================
// Unit Tests covering all API commands end-to-end
// ============================================================================

#[cfg(test)]
mod tests {
    use super::*;
    use doe_core::io::json::to_json_string;

    fn call_ok(cmd: &str, payload: &JsonValue) -> JsonValue {
        let raw = dispatch_command(cmd, &to_json_string(payload));
        let parsed = parse_json(&raw).expect("bridge must emit valid JSON");
        assert_eq!(
            parsed.get("ok").and_then(|v| v.as_bool()),
            Some(true),
            "command '{}' failed: {}",
            cmd,
            raw
        );
        parsed.get("data").cloned().expect("missing 'data' field")
    }

    fn call_err(cmd: &str, payload: &JsonValue) -> String {
        let raw = dispatch_command(cmd, &to_json_string(payload));
        let parsed = parse_json(&raw).expect("bridge must emit valid JSON");
        assert_eq!(parsed.get("ok").and_then(|v| v.as_bool()), Some(false));
        parsed
            .get("error")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string()
    }

    #[test]
    fn health_and_samples_roundtrip() {
        let h = call_ok("health", &obj(vec![]));
        assert_eq!(h.get("mode").and_then(|v| v.as_str()), Some("bridge"));

        let h_tauri = parse_json(&dispatch_command_with_mode("health", "{}", "tauri")).unwrap();
        assert_eq!(
            h_tauri
                .get("data")
                .and_then(|d| d.get("mode"))
                .and_then(|v| v.as_str()),
            Some("tauri")
        );

        let list = call_ok("list_samples", &obj(vec![]));
        let arr = list.as_array().unwrap();
        assert_eq!(arr.len(), 6);

        let ccd = call_ok(
            "load_sample",
            &obj(vec![("sample_id", JsonValue::from("montgomery_ccd_chemical"))]),
        );
        assert_eq!(ccd.get("rows").and_then(|v| v.as_array()).map(|a| a.len()), Some(13));

        let dsd = call_ok(
            "load_sample",
            &obj(vec![("sample_id", JsonValue::from("dsd_bioprocess_screening"))]),
        );
        assert_eq!(dsd.get("kind").and_then(|v| v.as_str()), Some("DefinitiveScreening"));
        assert_eq!(dsd.get("factors").and_then(|v| v.as_array()).map(|a| a.len()), Some(5));
        assert_eq!(dsd.get("rows").and_then(|v| v.as_array()).map(|a| a.len()), Some(15));
    }

    #[test]
    fn generate_all_design_kinds_and_terms() {
        let factors_2 = JsonValue::Array(vec![
            obj(vec![
                ("id", JsonValue::from("A")),
                ("name", JsonValue::from("Time")),
                ("units", JsonValue::from("min")),
                ("type", JsonValue::from("Numeric")),
                ("low", JsonValue::from(80.0)),
                ("high", JsonValue::from(90.0)),
            ]),
            obj(vec![
                ("id", JsonValue::from("B")),
                ("name", JsonValue::from("Temp")),
                ("units", JsonValue::from("C")),
                ("type", JsonValue::from("Numeric")),
                ("low", JsonValue::from(170.0)),
                ("high", JsonValue::from(180.0)),
            ]),
        ]);
        let responses = JsonValue::Array(vec![obj(vec![
            ("id", JsonValue::from("R1")),
            ("name", JsonValue::from("Yield")),
            ("units", JsonValue::from("%")),
        ])]);

        // TwoLevelFactorial
        let d1 = call_ok(
            "generate_design",
            &obj(vec![
                ("kind", JsonValue::from("TwoLevelFactorial")),
                (
                    "params",
                    obj(vec![
                        ("factors", factors_2.clone()),
                        ("responses", responses.clone()),
                        ("center_points_per_block", JsonValue::from(3usize)),
                    ]),
                ),
            ]),
        );
        assert_eq!(d1.get("rows").and_then(|v| v.as_array()).map(|a| a.len()), Some(7));

        // CentralComposite
        let d2 = call_ok(
            "generate_design",
            &obj(vec![
                ("kind", JsonValue::from("CentralComposite")),
                (
                    "params",
                    obj(vec![
                        ("factors", factors_2.clone()),
                        ("responses", responses.clone()),
                        ("alpha_mode", JsonValue::from("Rotatable")),
                        ("center_points_factorial", JsonValue::from(5usize)),
                    ]),
                ),
            ]),
        );
        assert_eq!(d2.get("rows").and_then(|v| v.as_array()).map(|a| a.len()), Some(13));

        // BoxBehnken (3 factors)
        let mut f3 = factors_2.as_array().unwrap().to_vec();
        f3.push(obj(vec![
            ("id", JsonValue::from("C")),
            ("name", JsonValue::from("Catalyst")),
            ("type", JsonValue::from("Numeric")),
            ("low", JsonValue::from(1.0)),
            ("high", JsonValue::from(3.0)),
        ]));
        let d3 = call_ok(
            "generate_design",
            &obj(vec![
                ("kind", JsonValue::from("BoxBehnken")),
                (
                    "params",
                    obj(vec![
                        ("factors", JsonValue::Array(f3.clone())),
                        ("responses", responses.clone()),
                        ("center_points", JsonValue::from(3usize)),
                    ]),
                ),
            ]),
        );
        assert_eq!(d3.get("rows").and_then(|v| v.as_array()).map(|a| a.len()), Some(15));

        // FractionalFactorial & PlackettBurman
        let mut f4 = f3.clone();
        f4.push(obj(vec![
            ("id", JsonValue::from("D")),
            ("name", JsonValue::from("Stir")),
            ("type", JsonValue::from("Numeric")),
            ("low", JsonValue::from(100.0)),
            ("high", JsonValue::from(200.0)),
        ]));
        let d4 = call_ok(
            "generate_design",
            &obj(vec![
                ("kind", JsonValue::from("FractionalFactorial")),
                (
                    "params",
                    obj(vec![
                        ("factors", JsonValue::Array(f4.clone())),
                        ("responses", responses.clone()),
                        ("fraction_p", JsonValue::from(1usize)),
                    ]),
                ),
            ]),
        );
        assert_eq!(d4.get("rows").and_then(|v| v.as_array()).map(|a| a.len()), Some(8));

        let d5 = call_ok(
            "generate_design",
            &obj(vec![
                ("kind", JsonValue::from("PlackettBurman")),
                (
                    "params",
                    obj(vec![
                        ("factors", JsonValue::Array(f4)),
                        ("responses", responses.clone()),
                        ("num_runs", JsonValue::from(12usize)),
                    ]),
                ),
            ]),
        );
        assert_eq!(d5.get("rows").and_then(|v| v.as_array()).map(|a| a.len()), Some(12));

        // GeneralFactorial
        let d6 = call_ok(
            "generate_design",
            &obj(vec![
                ("kind", JsonValue::from("GeneralFactorial")),
                (
                    "params",
                    obj(vec![
                        (
                            "factors",
                            JsonValue::Array(vec![obj(vec![
                                ("id", JsonValue::from("A")),
                                ("name", JsonValue::from("Power")),
                                ("type", JsonValue::from("Categoric")),
                                (
                                    "levels",
                                    JsonValue::Array(vec![
                                        JsonValue::from("160"),
                                        JsonValue::from("180"),
                                        JsonValue::from("200"),
                                    ]),
                                ),
                            ])]),
                        ),
                        ("responses", responses),
                        ("replicates", JsonValue::from(3usize)),
                    ]),
                ),
            ]),
        );
        assert_eq!(d6.get("rows").and_then(|v| v.as_array()).map(|a| a.len()), Some(9));

        // generate_terms
        let terms_res = call_ok(
            "generate_terms",
            &obj(vec![
                ("factors", factors_2),
                ("order", JsonValue::from("Quadratic")),
            ]),
        );
        assert_eq!(
            terms_res.get("labels").and_then(|v| v.as_array()).map(|a| a.len()),
            Some(5)
        );
    }

    #[test]
    fn full_analysis_graphs_prediction_optimization_pipeline() {
        let table = call_ok(
            "load_sample",
            &obj(vec![("sample_id", JsonValue::from("montgomery_ccd_chemical"))]),
        );
        let terms_out = call_ok(
            "generate_terms",
            &obj(vec![
                ("table", table.clone()),
                ("order", JsonValue::from("Quadratic")),
            ]),
        );
        let terms = terms_out.get("terms").unwrap().clone();

        // evaluate_design
        let eval = call_ok(
            "evaluate_design",
            &obj(vec![
                ("table", table.clone()),
                ("terms", terms.clone()),
                ("fds_samples", JsonValue::from(200usize)),
                ("se_grid_resolution", JsonValue::from(9usize)),
            ]),
        );
        assert!(eval.get("fds").is_some());
        assert!(eval.get("se_grid").is_some());

        // fit_summary
        let fs = call_ok(
            "fit_summary",
            &obj(vec![
                ("table", table.clone()),
                ("response_index", JsonValue::from(0usize)),
            ]),
        );
        assert_eq!(
            fs.get("suggested_order").and_then(|v| v.as_str()),
            Some("Quadratic")
        );

        let cfg_r0 = obj(vec![
            ("response_index", JsonValue::from(0usize)),
            ("transform", obj(vec![("type", JsonValue::from("None"))])),
            ("terms", terms.clone()),
            ("include_blocks", JsonValue::Bool(true)),
            ("include_curvature", JsonValue::Bool(false)),
            ("ss_type", JsonValue::from("TypeIII")),
            ("alpha", JsonValue::from(0.05)),
        ]);
        let cfg_r1 = obj(vec![
            ("response_index", JsonValue::from(1usize)),
            ("terms", terms.clone()),
        ]);

        // analyze_anova
        let anova = call_ok(
            "analyze_anova",
            &obj(vec![("table", table.clone()), ("config", cfg_r0.clone())]),
        );
        let r2 = anova
            .get("fit_stats")
            .and_then(|f| f.get("r_squared"))
            .and_then(|v| v.as_f64())
            .unwrap();
        assert!(r2 > 0.98, "expected Montgomery CCD R^2 > 0.98, got {}", r2);

        // reduce_model
        let red = call_ok(
            "reduce_model",
            &obj(vec![
                ("table", table.clone()),
                ("base_config", cfg_r0.clone()),
                ("candidate_terms", terms.clone()),
                ("method", JsonValue::from("Backward")),
                ("criterion", JsonValue::from("PValue")),
            ]),
        );
        assert!(red.get("report").is_some());

        // compute_box_cox & compute_diagnostics
        let bc = call_ok(
            "compute_box_cox",
            &obj(vec![("table", table.clone()), ("config", cfg_r0.clone())]),
        );
        assert!(bc.get("best_lambda").and_then(|v| v.as_f64()).is_some());

        let diag = call_ok(
            "compute_diagnostics",
            &obj(vec![("table", table.clone()), ("config", cfg_r0.clone())]),
        );
        assert_eq!(diag.get("n").and_then(|v| v.as_usize()), Some(13));

        // model_graphs (OneFactor, Interaction, Perturbation, Surface)
        for gt in ["OneFactor", "Interaction", "Perturbation", "Surface"] {
            let g = call_ok(
                "model_graphs",
                &obj(vec![
                    ("table", table.clone()),
                    ("config", cfg_r0.clone()),
                    ("graph_type", JsonValue::from(gt)),
                    ("factor_x", JsonValue::from(0usize)),
                    ("factor_y", JsonValue::from(1usize)),
                    ("resolution", JsonValue::from(11usize)),
                ]),
            );
            assert!(g.as_object().is_some());
        }

        // point_prediction & evaluate_confirmation
        let pred = call_ok(
            "point_prediction",
            &obj(vec![
                ("table", table.clone()),
                ("config", cfg_r0.clone()),
                (
                    "factor_values",
                    JsonValue::Array(vec![JsonValue::from(85.0), JsonValue::from(175.0)]),
                ),
            ]),
        );
        assert!(pred.get("predicted_mean").and_then(|v| v.as_f64()).unwrap() > 79.0);

        let conf = call_ok(
            "evaluate_confirmation",
            &obj(vec![
                ("table", table.clone()),
                ("config", cfg_r0.clone()),
                (
                    "factor_values",
                    JsonValue::Array(vec![JsonValue::from(85.0), JsonValue::from(175.0)]),
                ),
                (
                    "observed_runs",
                    JsonValue::Array(vec![JsonValue::from(79.8), JsonValue::from(80.1)]),
                ),
            ]),
        );
        assert_eq!(conf.get("passed").and_then(|v| v.as_bool()), Some(true));

        // numerical_optimization, desirability_grid, overlay_grid
        let configs = JsonValue::Array(vec![cfg_r0.clone(), cfg_r1]);
        let response_goals = JsonValue::Array(vec![
            obj(vec![
                ("response_index", JsonValue::from(0usize)),
                ("goal", JsonValue::from("Maximize")),
                ("lower", JsonValue::from(75.0)),
                ("upper", JsonValue::from(81.0)),
            ]),
            obj(vec![
                ("response_index", JsonValue::from(1usize)),
                ("goal", JsonValue::from("Target")),
                ("target", JsonValue::from(65.0)),
                ("lower", JsonValue::from(60.0)),
                ("upper", JsonValue::from(70.0)),
            ]),
        ]);
        let opt = call_ok(
            "numerical_optimization",
            &obj(vec![
                ("table", table.clone()),
                ("configs", configs.clone()),
                ("response_goals", response_goals.clone()),
                ("num_starts", JsonValue::from(10usize)),
                ("max_solutions", JsonValue::from(5usize)),
            ]),
        );
        assert!(
            !opt.get("solutions")
                .and_then(|v| v.as_array())
                .unwrap()
                .is_empty()
        );

        let dgrid = call_ok(
            "desirability_grid",
            &obj(vec![
                ("table", table.clone()),
                ("configs", configs.clone()),
                ("response_goals", response_goals),
                ("res_x", JsonValue::from(9usize)),
                ("res_y", JsonValue::from(9usize)),
            ]),
        );
        assert!(dgrid.get("d_max").and_then(|v| v.as_f64()).unwrap() > 0.5);

        let overlay = call_ok(
            "overlay_grid",
            &obj(vec![
                ("table", table.clone()),
                ("configs", configs),
                (
                    "criteria",
                    JsonValue::Array(vec![
                        obj(vec![
                            ("response_index", JsonValue::from(0usize)),
                            ("lower", JsonValue::from(78.5)),
                            ("upper", JsonValue::Null),
                        ]),
                        obj(vec![
                            ("response_index", JsonValue::from(1usize)),
                            ("lower", JsonValue::from(62.0)),
                            ("upper", JsonValue::from(68.0)),
                        ]),
                    ]),
                ),
                ("res_x", JsonValue::from(11usize)),
                ("res_y", JsonValue::from(11usize)),
            ]),
        );
        assert!(overlay.get("feasible_fraction").and_then(|v| v.as_f64()).is_some());

        // export_text & import_text roundtrips
        let doex_out = call_ok(
            "export_text",
            &obj(vec![
                ("format", JsonValue::from("doex")),
                ("table", table.clone()),
                ("analyses", JsonValue::Array(vec![cfg_r0.clone()])),
            ]),
        );
        let doex_content = doex_out.get("content").and_then(|v| v.as_str()).unwrap();
        let imported = call_ok(
            "import_text",
            &obj(vec![
                ("format", JsonValue::from("doex")),
                ("content", JsonValue::from(doex_content)),
            ]),
        );
        assert_eq!(
            imported
                .get("analyses")
                .and_then(|v| v.as_array())
                .map(|a| a.len()),
            Some(1)
        );

        let csv_out = call_ok(
            "export_text",
            &obj(vec![
                ("format", JsonValue::from("csv")),
                ("table", table.clone()),
            ]),
        );
        let csv_content = csv_out.get("content").and_then(|v| v.as_str()).unwrap();
        let reimp_csv = call_ok(
            "import_text",
            &obj(vec![
                ("format", JsonValue::from("exported_csv")),
                ("content", JsonValue::from(csv_content)),
                ("num_responses", JsonValue::from(3usize)),
            ]),
        );
        assert_eq!(
            reimp_csv
                .get("design")
                .and_then(|d| d.get("rows"))
                .and_then(|r| r.as_array())
                .map(|a| a.len()),
            Some(13)
        );

        let html_out = call_ok(
            "export_text",
            &obj(vec![
                ("format", JsonValue::from("html_report")),
                ("table", table.clone()),
                ("analyses", JsonValue::Array(vec![cfg_r0.clone()])),
                ("lang", JsonValue::from("th")),
            ]),
        );
        assert!(html_out
            .get("content")
            .and_then(|v| v.as_str())
            .unwrap()
            .contains("ANOVA"));

        // Binary XLSX export -> re-import roundtrip
        let xlsx_out = call_ok(
            "export_binary_base64",
            &obj(vec![
                ("format", JsonValue::from("xlsx")),
                ("table", table.clone()),
                ("analyses", JsonValue::Array(vec![cfg_r0.clone()])),
                ("lang", JsonValue::from("en")),
            ]),
        );
        let xlsx_b64 = xlsx_out.get("base64").and_then(|v| v.as_str()).unwrap();
        assert!(!xlsx_b64.is_empty());
        let xlsx_imp = call_ok(
            "import_xlsx_base64",
            &obj(vec![
                ("base64", JsonValue::from(xlsx_b64)),
                ("name", JsonValue::from("XLSX Roundtrip")),
                ("response_cols", JsonValue::Array(vec![JsonValue::from(6usize)])),
            ]),
        );
        assert_eq!(
            xlsx_imp
                .get("design")
                .and_then(|d| d.get("rows"))
                .and_then(|r| r.as_array())
                .map(|a| a.len()),
            Some(13)
        );

        // Binary DOCX report export (Thai)
        let docx_out = call_ok(
            "export_binary_base64",
            &obj(vec![
                ("format", JsonValue::from("docx")),
                ("table", table),
                ("analyses", JsonValue::Array(vec![cfg_r0])),
                ("lang", JsonValue::from("th")),
            ]),
        );
        let docx_b64 = docx_out.get("base64").and_then(|v| v.as_str()).unwrap();
        let docx_bytes = zip::base64_decode(docx_b64).unwrap();
        assert!(docx_bytes.starts_with(b"PK\x03\x04"));
    }

    #[test]
    fn factorial_effects_and_post_hoc_and_cube() {
        // Factorial effects on 2^4 filtration
        let filt = call_ok(
            "load_sample",
            &obj(vec![("sample_id", JsonValue::from("montgomery_2k_filtration"))]),
        );
        let eff = call_ok(
            "factorial_effects",
            &obj(vec![
                ("table", filt),
                ("response_index", JsonValue::from(0usize)),
                ("max_order", JsonValue::from(4usize)),
            ]),
        );
        assert_eq!(
            eff.get("effects").and_then(|v| v.as_array()).map(|a| a.len()),
            Some(15)
        );

        // Post-hoc on one_way_etch_rate
        let etch = call_ok(
            "load_sample",
            &obj(vec![("sample_id", JsonValue::from("one_way_etch_rate"))]),
        );
        let cfg_1way = obj(vec![
            ("response_index", JsonValue::from(0usize)),
            (
                "terms",
                JsonValue::Array(vec![JsonValue::Array(vec![JsonValue::Array(vec![
                    JsonValue::from(0usize),
                    JsonValue::from(1usize),
                ])])]),
            ),
        ]);
        let ph = call_ok(
            "post_hoc",
            &obj(vec![
                ("table", etch),
                ("config", cfg_1way),
                ("factor_index", JsonValue::from(0usize)),
                ("method", JsonValue::from("TukeyHsd")),
            ]),
        );
        assert_eq!(
            ph.get("pairs").and_then(|v| v.as_array()).map(|a| a.len()),
            Some(6)
        );

        // Cube plot on 3-factor Box-Behnken
        let bbd = call_ok(
            "load_sample",
            &obj(vec![("sample_id", JsonValue::from("box_behnken_3factor"))]),
        );
        let terms_bbd = call_ok(
            "generate_terms",
            &obj(vec![
                ("table", bbd.clone()),
                ("order", JsonValue::from("Quadratic")),
            ]),
        );
        let cfg_bbd = obj(vec![
            ("response_index", JsonValue::from(0usize)),
            ("terms", terms_bbd.get("terms").unwrap().clone()),
        ]);
        let cube = call_ok(
            "model_graphs",
            &obj(vec![
                ("table", bbd),
                ("config", cfg_bbd),
                ("graph_type", JsonValue::from("Cube")),
                ("factor_x", JsonValue::from(0usize)),
                ("factor_y", JsonValue::from(1usize)),
                ("factor_z", JsonValue::from(2usize)),
            ]),
        );
        assert_eq!(
            cube.get("corners").and_then(|v| v.as_array()).map(|a| a.len()),
            Some(8)
        );

        // Unknown command returns structured error envelope
        let err = call_err("nonexistent_cmd", &obj(vec![]));
        assert!(err.contains("Unknown command"));
    }

    #[test]
    fn v020_generate_dsd_and_d_optimal() {
        let factors_4 = JsonValue::Array(vec![
            obj(vec![
                ("id", JsonValue::from("A")),
                ("name", JsonValue::from("pH")),
                ("type", JsonValue::from("Numeric")),
                ("low", JsonValue::from(6.0)),
                ("high", JsonValue::from(8.0)),
            ]),
            obj(vec![
                ("id", JsonValue::from("B")),
                ("name", JsonValue::from("Temp")),
                ("units", JsonValue::from("C")),
                ("type", JsonValue::from("Numeric")),
                ("low", JsonValue::from(30.0)),
                ("high", JsonValue::from(40.0)),
            ]),
            obj(vec![
                ("id", JsonValue::from("C")),
                ("name", JsonValue::from("RPM")),
                ("type", JsonValue::from("Numeric")),
                ("low", JsonValue::from(150.0)),
                ("high", JsonValue::from(350.0)),
            ]),
            obj(vec![
                ("id", JsonValue::from("D")),
                ("name", JsonValue::from("Feed")),
                ("type", JsonValue::from("Numeric")),
                ("low", JsonValue::from(2.0)),
                ("high", JsonValue::from(10.0)),
            ]),
        ]);
        let responses = JsonValue::Array(vec![obj(vec![
            ("id", JsonValue::from("R1")),
            ("name", JsonValue::from("Titer")),
            ("units", JsonValue::from("g/L")),
        ])]);

        // DefinitiveScreening (4 factors -> 2*4 + 1 + 2 extra = 11 runs)
        let dsd = call_ok(
            "generate_design",
            &obj(vec![
                ("kind", JsonValue::from("DefinitiveScreening")),
                (
                    "params",
                    obj(vec![
                        ("name", JsonValue::from("DSD 4F")),
                        ("factors", factors_4.clone()),
                        ("responses", responses.clone()),
                        ("extra_center_points", JsonValue::from(2usize)),
                        ("blocks", JsonValue::from(1usize)),
                        ("randomize", JsonValue::Bool(true)),
                        ("seed", JsonValue::from(123u64)),
                    ]),
                ),
            ]),
        );
        assert_eq!(
            dsd.get("kind").and_then(|v| v.as_str()),
            Some("DefinitiveScreening")
        );
        assert_eq!(
            dsd.get("rows").and_then(|v| v.as_array()).map(|a| a.len()),
            Some(11)
        );

        // Alias "DSD" with defaults
        let dsd_alias = call_ok(
            "generate_design",
            &obj(vec![
                ("kind", JsonValue::from("DSD")),
                (
                    "params",
                    obj(vec![
                        ("factors", factors_4.clone()),
                        ("responses", responses.clone()),
                    ]),
                ),
            ]),
        );
        assert_eq!(
            dsd_alias
                .get("rows")
                .and_then(|v| v.as_array())
                .map(|a| a.len()),
            Some(9)
        );

        // DOptimal (4 factors Quadratic -> p=15, num_runs=20)
        let dopt = call_ok(
            "generate_design",
            &obj(vec![
                ("kind", JsonValue::from("DOptimal")),
                (
                    "params",
                    obj(vec![
                        ("name", JsonValue::from("D-Opt 4F Quad")),
                        ("factors", factors_4.clone()),
                        ("responses", responses.clone()),
                        ("model_order", JsonValue::from("Quadratic")),
                        ("num_runs", JsonValue::from(20usize)),
                        ("center_points", JsonValue::from(2usize)),
                        ("num_starts", JsonValue::from(8usize)),
                        ("randomize", JsonValue::Bool(true)),
                        ("seed", JsonValue::from(77u64)),
                    ]),
                ),
            ]),
        );
        assert_eq!(dopt.get("kind").and_then(|v| v.as_str()), Some("DOptimal"));
        assert_eq!(
            dopt.get("rows").and_then(|v| v.as_array()).map(|a| a.len()),
            Some(20)
        );

        // Alias "d_optimal" with default num_runs = p + 5
        let dopt_alias = call_ok(
            "generate_design",
            &obj(vec![
                ("kind", JsonValue::from("d_optimal")),
                (
                    "params",
                    obj(vec![
                        ("factors", factors_4),
                        ("responses", responses),
                        ("model_order", JsonValue::from("Linear")),
                        ("num_starts", JsonValue::from(4usize)),
                        ("seed", JsonValue::Null),
                    ]),
                ),
            ]),
        );
        assert_eq!(
            dopt_alias
                .get("rows")
                .and_then(|v| v.as_array())
                .map(|a| a.len()),
            Some(10) // p = 5, default num_runs = p + 5 = 10
        );
    }

    #[test]
    fn v020_augment_design_modes() {
        // 1. FoldOverAll on 2^(4-1) fractional factorial (8 runs -> 16 runs)
        let factors_4 = JsonValue::Array(vec![
            obj(vec![
                ("id", JsonValue::from("A")),
                ("name", JsonValue::from("A")),
                ("type", JsonValue::from("Numeric")),
                ("low", JsonValue::from(-1.0)),
                ("high", JsonValue::from(1.0)),
            ]),
            obj(vec![
                ("id", JsonValue::from("B")),
                ("name", JsonValue::from("B")),
                ("type", JsonValue::from("Numeric")),
                ("low", JsonValue::from(-1.0)),
                ("high", JsonValue::from(1.0)),
            ]),
            obj(vec![
                ("id", JsonValue::from("C")),
                ("name", JsonValue::from("C")),
                ("type", JsonValue::from("Numeric")),
                ("low", JsonValue::from(-1.0)),
                ("high", JsonValue::from(1.0)),
            ]),
            obj(vec![
                ("id", JsonValue::from("D")),
                ("name", JsonValue::from("D")),
                ("type", JsonValue::from("Numeric")),
                ("low", JsonValue::from(-1.0)),
                ("high", JsonValue::from(1.0)),
            ]),
        ]);
        let ff = call_ok(
            "generate_design",
            &obj(vec![
                ("kind", JsonValue::from("FractionalFactorial")),
                (
                    "params",
                    obj(vec![
                        ("factors", factors_4),
                        ("fraction_p", JsonValue::from(1usize)),
                    ]),
                ),
            ]),
        );
        let folded = call_ok(
            "augment_design",
            &obj(vec![
                ("table", ff.clone()),
                ("mode", JsonValue::from("FoldOverAll")),
                ("randomize_new_runs", JsonValue::Bool(false)),
            ]),
        );
        assert_eq!(
            folded
                .get("rows")
                .and_then(|v| v.as_array())
                .map(|a| a.len()),
            Some(16)
        );

        // 2. FoldOverSingle (snake_case alias)
        let folded_single = call_ok(
            "augment_design",
            &obj(vec![
                ("table", ff),
                ("mode", JsonValue::from("fold_over_single")),
                ("factor_index", JsonValue::from(0usize)),
                ("randomize_new_runs", JsonValue::Bool(true)),
                ("seed", JsonValue::from(99u64)),
            ]),
        );
        assert_eq!(
            folded_single
                .get("rows")
                .and_then(|v| v.as_array())
                .map(|a| a.len()),
            Some(16)
        );

        // 3. AddAxialToCcd on montgomery_2k_center_yield (9 runs + 4 axial + 2 center = 15 runs)
        let cur = call_ok(
            "load_sample",
            &obj(vec![(
                "sample_id",
                JsonValue::from("montgomery_2k_center_yield"),
            )]),
        );
        let ccd_aug = call_ok(
            "augment_design",
            &obj(vec![
                ("table", cur.clone()),
                ("mode", JsonValue::from("AddAxialToCcd")),
                ("alpha_mode", JsonValue::from("Custom")),
                ("alpha_value", JsonValue::from(1.41421356)),
                ("center_points", JsonValue::from(2usize)),
                ("randomize_new_runs", JsonValue::Bool(false)),
            ]),
        );
        assert_eq!(
            ccd_aug.get("kind").and_then(|v| v.as_str()),
            Some("CentralComposite")
        );
        assert_eq!(
            ccd_aug
                .get("rows")
                .and_then(|v| v.as_array())
                .map(|a| a.len()),
            Some(15)
        );

        // 4. AddCenterPoints & ReplicateRuns (snake_case aliases)
        let centers_aug = call_ok(
            "augment_design",
            &obj(vec![
                ("table", cur.clone()),
                ("mode", JsonValue::from("add_center_points")),
                ("count", JsonValue::from(3usize)),
                ("new_block", JsonValue::Bool(true)),
            ]),
        );
        assert_eq!(
            centers_aug
                .get("rows")
                .and_then(|v| v.as_array())
                .map(|a| a.len()),
            Some(12)
        );

        let rep_aug = call_ok(
            "augment_design",
            &obj(vec![
                ("table", cur),
                ("mode", JsonValue::from("replicate_runs")),
                ("copies", JsonValue::from(1usize)),
                ("new_block", JsonValue::Bool(true)),
            ]),
        );
        assert_eq!(
            rep_aug
                .get("rows")
                .and_then(|v| v.as_array())
                .map(|a| a.len()),
            Some(18)
        );
    }

    #[test]
    fn v020_post_hoc_dunnett_games_howell_and_variance_test() {
        let etch = call_ok(
            "load_sample",
            &obj(vec![("sample_id", JsonValue::from("one_way_etch_rate"))]),
        );
        let cfg_1way = obj(vec![
            ("response_index", JsonValue::from(0usize)),
            (
                "terms",
                JsonValue::Array(vec![JsonValue::Array(vec![JsonValue::Array(vec![
                    JsonValue::from(0usize),
                    JsonValue::from(1usize),
                ])])]),
            ),
        ]);

        // Dunnett with explicit control_level
        let dunnett = call_ok(
            "post_hoc",
            &obj(vec![
                ("table", etch.clone()),
                ("config", cfg_1way.clone()),
                ("factor_index", JsonValue::from(0usize)),
                ("method", JsonValue::from("Dunnett")),
                ("control_level", JsonValue::from("160")),
            ]),
        );
        assert_eq!(dunnett.get("method").and_then(|v| v.as_str()), Some("Dunnett"));
        assert_eq!(
            dunnett.get("control_level").and_then(|v| v.as_str()),
            Some("160")
        );
        assert_eq!(
            dunnett
                .get("pairs")
                .and_then(|v| v.as_array())
                .map(|a| a.len()),
            Some(3)
        );
        let vt = dunnett
            .get("variance_test")
            .and_then(|v| v.as_object())
            .expect("variance_test should be present");
        assert!(vt.iter().any(|(k, v)| k == "num_groups" && v.as_usize() == Some(4)));
        assert!(vt
            .iter()
            .any(|(k, v)| k == "equal_variances_assumed" && v.as_bool() == Some(true)));
        assert!(vt
            .iter()
            .any(|(k, v)| k == "levene_bf_p" && v.as_f64().is_some()));
        assert!(vt
            .iter()
            .any(|(k, v)| k == "bartlett_p" && v.as_f64().is_some()));
        assert!(vt
            .iter()
            .any(|(k, v)| k == "message_en" && !v.as_str().unwrap_or("").is_empty()));
        assert!(vt
            .iter()
            .any(|(k, v)| k == "message_th" && !v.as_str().unwrap_or("").is_empty()));

        // GamesHowell (snake_case alias) with empty control_level -> treated as None
        let gh = call_ok(
            "post_hoc",
            &obj(vec![
                ("table", etch),
                ("config", cfg_1way),
                ("factor_index", JsonValue::from(0usize)),
                ("method", JsonValue::from("games_howell")),
                ("control_level", JsonValue::from("")),
            ]),
        );
        assert_eq!(
            gh.get("method").and_then(|v| v.as_str()),
            Some("GamesHowell")
        );
        assert_eq!(
            gh.get("pairs").and_then(|v| v.as_array()).map(|a| a.len()),
            Some(6)
        );
        assert!(gh.get("control_level").map(|v| v.is_null()).unwrap_or(false));
        assert!(gh.get("variance_test").and_then(|v| v.as_object()).is_some());
    }

    #[test]
    fn v020_report_options_with_embedded_png_charts() {
        // Minimal valid 1x1 PNG (signature + IHDR + IDAT + IEND)
        const TINY_PNG_B64: &str = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==";

        let table = call_ok(
            "load_sample",
            &obj(vec![(
                "sample_id",
                JsonValue::from("montgomery_ccd_chemical"),
            )]),
        );
        let terms_out = call_ok(
            "generate_terms",
            &obj(vec![
                ("table", table.clone()),
                ("order", JsonValue::from("Quadratic")),
            ]),
        );
        let cfg = obj(vec![
            ("response_index", JsonValue::from(0usize)),
            ("terms", terms_out.get("terms").unwrap().clone()),
        ]);

        let report_options = obj(vec![
            ("author", JsonValue::from("Dr. Ada Lovelace")),
            ("organization", JsonValue::from("LuminaDOE Lab")),
            ("include_summary", JsonValue::Bool(true)),
            ("include_run_table", JsonValue::Bool(false)),
            ("include_anova", JsonValue::Bool(true)),
            ("include_equations", JsonValue::Bool(true)),
            ("include_alerts", JsonValue::Bool(true)),
            ("include_charts", JsonValue::Bool(true)),
            (
                "charts",
                JsonValue::Array(vec![
                    obj(vec![
                        ("title", JsonValue::from("Response Surface Contour")),
                        ("caption", JsonValue::from("Figure 1: Yield contour")),
                        (
                            "png_base64",
                            JsonValue::from(format!("data:image/png;base64,{}", TINY_PNG_B64)),
                        ),
                    ]),
                    obj(vec![
                        ("title", JsonValue::from("Residuals Plot")),
                        ("caption", JsonValue::from("Figure 2: Normal plot")),
                        ("png_base64", JsonValue::from(TINY_PNG_B64)),
                    ]),
                ]),
            ),
        ]);

        // HTML report with report_options + charts
        let html_out = call_ok(
            "export_text",
            &obj(vec![
                ("format", JsonValue::from("html_report")),
                ("table", table.clone()),
                ("analyses", JsonValue::Array(vec![cfg.clone()])),
                ("lang", JsonValue::from("en")),
                ("report_options", report_options.clone()),
            ]),
        );
        let html = html_out.get("content").and_then(|v| v.as_str()).unwrap();
        assert!(html.contains("Dr. Ada Lovelace"));
        assert!(html.contains("LuminaDOE Lab"));
        assert!(html.contains("Response Surface Contour"));
        assert!(html.contains("data:image/png;base64,"));

        // DOCX report with report_options + charts
        let docx_out = call_ok(
            "export_binary_base64",
            &obj(vec![
                ("format", JsonValue::from("docx")),
                ("table", table),
                ("analyses", JsonValue::Array(vec![cfg])),
                ("lang", JsonValue::from("en")),
                ("report_options", report_options),
            ]),
        );
        let docx_b64 = docx_out.get("base64").and_then(|v| v.as_str()).unwrap();
        let docx_bytes = zip::base64_decode(docx_b64).unwrap();
        assert!(docx_bytes.starts_with(b"PK\x03\x04"));
        let archive = zip::ZipReader::from_bytes(&docx_bytes).expect("valid DOCX zip archive");
        assert!(archive.contains("word/media/image1.png"));
        assert!(archive.contains("word/media/image2.png"));
        let doc_xml = archive.read_file_string("word/document.xml").unwrap();
        assert!(doc_xml.contains("Dr. Ada Lovelace"));
        assert!(doc_xml.contains("LuminaDOE Lab"));
        assert!(doc_xml.contains("Response Surface Contour"));
    }
}

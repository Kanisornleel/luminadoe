use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use doe_core::io::json::{parse_json, to_json_string, JsonValue};
use doe_core::io::zip::base64_decode;
use tauri_plugin_dialog::DialogExt;

/// Maximum file size (32 MiB) accepted when opening a `.doex` or `.dxpx` file via OS association.
const MAX_LAUNCH_FILE_BYTES: u64 = 32 * 1024 * 1024;
/// Maximum file size (64 MiB) allowed for native Save As export writes.
const MAX_EXPORT_FILE_BYTES: usize = 64 * 1024 * 1024;

/// Holds an optional `.doex` or `.dxpx` file path passed on the command line when the user
/// double-clicks an associated project file on Windows.
struct LaunchFileState(Mutex<Option<PathBuf>>);

/// Core dispatcher shared by both `doe_invoke` and every named Tauri IPC command.
///
/// Delegates 100% of statistical and I/O logic to `doe_bridge::api::dispatch_command`,
/// overriding only `health.data.mode` from `"bridge"` to `"tauri"` so the frontend can
/// distinguish native Windows WebView2 execution from the local HTTP dev bridge.
pub fn dispatch_tauri_command(cmd: &str, payload_json: &str) -> String {
    let raw = doe_bridge::api::dispatch_command(cmd, payload_json);
    if cmd != "health" {
        return raw;
    }

    override_health_mode_tauri(&raw)
}

fn override_health_mode_tauri(raw_health_json: &str) -> String {
    if let Ok(mut root) = parse_json(raw_health_json) {
        if let Some(JsonValue::Object(entries)) = root.get_mut("data") {
            let mut updated = false;
            for (k, v) in entries.iter_mut() {
                if k == "mode" {
                    *v = JsonValue::String("tauri".to_string());
                    updated = true;
                }
            }
            if !updated {
                entries.push(("mode".to_string(), JsonValue::String("tauri".to_string())));
            }
            return to_json_string(&root);
        }
    }

    let fallback = JsonValue::Object(vec![
        ("ok".to_string(), JsonValue::Bool(true)),
        (
            "data".to_string(),
            JsonValue::Object(vec![
                (
                    "engine".to_string(),
                    JsonValue::String("LuminaDOE doe_core".to_string()),
                ),
                (
                    "version".to_string(),
                    JsonValue::String(env!("CARGO_PKG_VERSION").to_string()),
                ),
                ("mode".to_string(), JsonValue::String("tauri".to_string())),
            ]),
        ),
    ]);
    to_json_string(&fallback)
}

fn json_ok(data: JsonValue) -> String {
    to_json_string(&JsonValue::Object(vec![
        ("ok".to_string(), JsonValue::Bool(true)),
        ("data".to_string(), data),
    ]))
}

fn json_err(message: &str) -> String {
    to_json_string(&JsonValue::Object(vec![
        ("ok".to_string(), JsonValue::Bool(false)),
        ("error".to_string(), JsonValue::String(message.to_string())),
    ]))
}

fn supported_launch_format(path: &Path) -> Option<&'static str> {
    let ext = path.extension()?.to_str()?.to_ascii_lowercase();
    match ext.as_str() {
        "doex" => Some("doex"),
        "dxpx" => Some("dxpx"),
        _ => None,
    }
}

fn detect_launch_file() -> Option<PathBuf> {
    let arg = std::env::args_os().nth(1)?;
    let path = PathBuf::from(arg);
    if supported_launch_format(&path).is_some() && path.is_file() {
        Some(path)
    } else {
        None
    }
}

/// Universal IPC entry point accepting any command defined in `docs/API_CONTRACT.md`.
///
/// Frontend usage:
/// `window.__TAURI__.core.invoke("doe_invoke", { cmd: "analyze_anova", payloadJson: JSON.stringify(req) })`
#[tauri::command]
fn doe_invoke(cmd: String, payload_json: Option<String>) -> String {
    let payload = payload_json.as_deref().unwrap_or("{}");
    dispatch_tauri_command(&cmd, payload)
}

/// Returns and clears the `.doex` or `.dxpx` file passed as a Windows file-association launch argument.
///
/// Returns `{ "ok": true, "data": null }` when launched normally without a project file, or
/// `{ "ok": true, "data": { "format": "doex"|"dxpx", "filename": "...", "content": "..." } }`.
#[tauri::command]
fn take_launch_file(state: tauri::State<'_, LaunchFileState>) -> String {
    let path_opt = match state.0.lock() {
        Ok(mut guard) => guard.take(),
        Err(_) => return json_err("Failed to acquire launch file state lock."),
    };

    let Some(path) = path_opt else {
        return json_ok(JsonValue::Null);
    };

    let Some(format) = supported_launch_format(&path) else {
        return json_err("Unsupported launch file extension.");
    };

    match fs::metadata(&path) {
        Ok(meta) if meta.len() > MAX_LAUNCH_FILE_BYTES => {
            return json_err("Launch file exceeds the 32 MiB safety limit.");
        }
        Ok(_) => {}
        Err(err) => return json_err(&format!("Failed to inspect launch file: {err}")),
    }

    let content = match fs::read_to_string(&path) {
        Ok(text) => text,
        Err(err) => return json_err(&format!("Failed to read launch file as UTF-8: {err}")),
    };

    let filename = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("project")
        .to_string();

    json_ok(JsonValue::Object(vec![
        ("format".to_string(), JsonValue::String(format.to_string())),
        ("filename".to_string(), JsonValue::String(filename)),
        ("content".to_string(), JsonValue::String(content)),
    ]))
}

fn sanitize_export_filename(name: &str) -> String {
    let base = Path::new(name)
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("luminadoe-export")
        .trim();
    let cleaned: String = base
        .chars()
        .map(|c| match c {
            '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*' => '_',
            c if c.is_control() => '_',
            c => c,
        })
        .collect();
    if cleaned.is_empty() || cleaned == "." || cleaned == ".." {
        "luminadoe-export".to_string()
    } else {
        cleaned
    }
}

fn file_filter_for(filename: &str) -> Option<(&'static str, &'static str)> {
    let ext = Path::new(filename)
        .extension()
        .and_then(|e| e.to_str())?
        .to_ascii_lowercase();
    match ext.as_str() {
        "doex" => Some(("LuminaDOE Project (*.doex)", "doex")),
        "xlsx" => Some(("Excel Workbook (*.xlsx)", "xlsx")),
        "docx" => Some(("Word Document (*.docx)", "docx")),
        "csv" => Some(("CSV Table (*.csv)", "csv")),
        "tsv" => Some(("Tab-Separated Values (*.tsv)", "tsv")),
        "html" | "htm" => Some(("HTML Report (*.html)", "html")),
        "svg" => Some(("Scalable Vector Graphics (*.svg)", "svg")),
        "png" => Some(("PNG Image (*.png)", "png")),
        _ => None,
    }
}

/// Opens a native Windows Save As dialog and writes decoded binary/text export data to disk.
///
/// Frontend usage:
/// `window.__TAURI__.core.invoke("save_export_file", { filename, base64Data })`
#[tauri::command]
async fn save_export_file(
    app: tauri::AppHandle,
    filename: String,
    base64_data: String,
) -> String {
    let safe_name = sanitize_export_filename(&filename);
    let cleaned_b64 = match base64_data.split_once(";base64,") {
        Some((_, tail)) => tail,
        None => base64_data.as_str(),
    };
    let bytes = match base64_decode(cleaned_b64) {
        Ok(b) => b,
        Err(err) => return json_err(&format!("Invalid export payload: {err}")),
    };
    if bytes.len() > MAX_EXPORT_FILE_BYTES {
        return json_err("Export payload exceeds the 64 MiB safety limit.");
    }

    let picked_res = tauri::async_runtime::spawn_blocking(move || {
        let mut builder = app.dialog().file().set_file_name(&safe_name);
        if let Some((label, ext)) = file_filter_for(&safe_name) {
            builder = builder.add_filter(label, &[ext]);
        }
        builder.blocking_save_file()
    })
    .await;

    let picked = match picked_res {
        Ok(opt) => opt,
        Err(err) => return json_err(&format!("Save dialog task failed: {err}")),
    };

    let Some(file_path) = picked else {
        return json_ok(JsonValue::Object(vec![
            ("saved".to_string(), JsonValue::Bool(false)),
            ("cancelled".to_string(), JsonValue::Bool(true)),
        ]));
    };

    let dest = match file_path.into_path() {
        Ok(p) => p,
        Err(err) => return json_err(&format!("Invalid destination path: {err}")),
    };

    if let Err(err) = fs::write(&dest, &bytes) {
        return json_err(&format!("Failed to write file '{}': {err}", dest.display()));
    }

    json_ok(JsonValue::Object(vec![
        ("saved".to_string(), JsonValue::Bool(true)),
        ("cancelled".to_string(), JsonValue::Bool(false)),
        ("path".to_string(), JsonValue::String(dest.display().to_string())),
    ]))
}

// -----------------------------------------------------------------------------
// Named IPC commands matching `docs/API_CONTRACT.md` 1:1
// Frontend usage:
// `window.__TAURI__.core.invoke("<command>", { payloadJson: JSON.stringify(req) })`
// -----------------------------------------------------------------------------

#[tauri::command]
fn list_samples(payload_json: Option<String>) -> String {
    dispatch_tauri_command("list_samples", payload_json.as_deref().unwrap_or("{}"))
}

#[tauri::command]
fn load_sample(payload_json: Option<String>) -> String {
    dispatch_tauri_command("load_sample", payload_json.as_deref().unwrap_or("{}"))
}

#[tauri::command]
fn generate_design(payload_json: Option<String>) -> String {
    dispatch_tauri_command("generate_design", payload_json.as_deref().unwrap_or("{}"))
}

#[tauri::command]
fn generate_terms(payload_json: Option<String>) -> String {
    dispatch_tauri_command("generate_terms", payload_json.as_deref().unwrap_or("{}"))
}

#[tauri::command]
fn evaluate_design(payload_json: Option<String>) -> String {
    dispatch_tauri_command("evaluate_design", payload_json.as_deref().unwrap_or("{}"))
}

#[tauri::command]
fn fit_summary(payload_json: Option<String>) -> String {
    dispatch_tauri_command("fit_summary", payload_json.as_deref().unwrap_or("{}"))
}

#[tauri::command]
fn analyze_anova(payload_json: Option<String>) -> String {
    dispatch_tauri_command("analyze_anova", payload_json.as_deref().unwrap_or("{}"))
}

#[tauri::command]
fn factorial_effects(payload_json: Option<String>) -> String {
    dispatch_tauri_command("factorial_effects", payload_json.as_deref().unwrap_or("{}"))
}

#[tauri::command]
fn reduce_model(payload_json: Option<String>) -> String {
    dispatch_tauri_command("reduce_model", payload_json.as_deref().unwrap_or("{}"))
}

#[tauri::command]
fn post_hoc(payload_json: Option<String>) -> String {
    dispatch_tauri_command("post_hoc", payload_json.as_deref().unwrap_or("{}"))
}

#[tauri::command]
fn compute_box_cox(payload_json: Option<String>) -> String {
    dispatch_tauri_command("compute_box_cox", payload_json.as_deref().unwrap_or("{}"))
}

#[tauri::command]
fn compute_diagnostics(payload_json: Option<String>) -> String {
    dispatch_tauri_command(
        "compute_diagnostics",
        payload_json.as_deref().unwrap_or("{}"),
    )
}

#[tauri::command]
fn model_graphs(payload_json: Option<String>) -> String {
    dispatch_tauri_command("model_graphs", payload_json.as_deref().unwrap_or("{}"))
}

#[tauri::command]
fn point_prediction(payload_json: Option<String>) -> String {
    dispatch_tauri_command("point_prediction", payload_json.as_deref().unwrap_or("{}"))
}

#[tauri::command]
fn evaluate_confirmation(payload_json: Option<String>) -> String {
    dispatch_tauri_command(
        "evaluate_confirmation",
        payload_json.as_deref().unwrap_or("{}"),
    )
}

#[tauri::command]
fn numerical_optimization(payload_json: Option<String>) -> String {
    dispatch_tauri_command(
        "numerical_optimization",
        payload_json.as_deref().unwrap_or("{}"),
    )
}

#[tauri::command]
fn desirability_grid(payload_json: Option<String>) -> String {
    dispatch_tauri_command("desirability_grid", payload_json.as_deref().unwrap_or("{}"))
}

#[tauri::command]
fn overlay_grid(payload_json: Option<String>) -> String {
    dispatch_tauri_command("overlay_grid", payload_json.as_deref().unwrap_or("{}"))
}

#[tauri::command]
fn import_text(payload_json: Option<String>) -> String {
    dispatch_tauri_command("import_text", payload_json.as_deref().unwrap_or("{}"))
}

#[tauri::command]
fn export_text(payload_json: Option<String>) -> String {
    dispatch_tauri_command("export_text", payload_json.as_deref().unwrap_or("{}"))
}

#[tauri::command]
fn import_xlsx_base64(payload_json: Option<String>) -> String {
    dispatch_tauri_command(
        "import_xlsx_base64",
        payload_json.as_deref().unwrap_or("{}"),
    )
}

#[tauri::command]
fn export_binary_base64(payload_json: Option<String>) -> String {
    dispatch_tauri_command(
        "export_binary_base64",
        payload_json.as_deref().unwrap_or("{}"),
    )
}

#[tauri::command]
fn health(payload_json: Option<String>) -> String {
    dispatch_tauri_command("health", payload_json.as_deref().unwrap_or("{}"))
}

/// Initializes and runs the LuminaDOE Tauri v2 desktop application.
#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let initial_file = detect_launch_file();

    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .manage(LaunchFileState(Mutex::new(initial_file)))
        .invoke_handler(tauri::generate_handler![
            doe_invoke,
            take_launch_file,
            save_export_file,
            list_samples,
            load_sample,
            generate_design,
            generate_terms,
            evaluate_design,
            fit_summary,
            analyze_anova,
            factorial_effects,
            reduce_model,
            post_hoc,
            compute_box_cox,
            compute_diagnostics,
            model_graphs,
            point_prediction,
            evaluate_confirmation,
            numerical_optimization,
            desirability_grid,
            overlay_grid,
            import_text,
            export_text,
            import_xlsx_base64,
            export_binary_base64,
            health,
        ])
        .run(tauri::generate_context!())
        .expect("error while running LuminaDOE desktop application");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn health_mode_is_overridden_to_tauri() {
        let bridge_resp = r#"{"ok":true,"data":{"engine":"LuminaDOE doe_core","version":"0.1.1","mode":"bridge"}}"#;
        let tauri_resp = override_health_mode_tauri(bridge_resp);
        let parsed = parse_json(&tauri_resp).expect("valid JSON");
        assert_eq!(parsed.get("ok").and_then(|v| v.as_bool()), Some(true));
        let data = parsed.get("data").expect("data object");
        assert_eq!(data.get("mode").and_then(|v| v.as_str()), Some("tauri"));
        assert_eq!(
            data.get("engine").and_then(|v| v.as_str()),
            Some("LuminaDOE doe_core")
        );
    }

    #[test]
    fn launch_extension_whitelist_accepts_only_doex_and_dxpx() {
        assert_eq!(
            supported_launch_format(Path::new("study.doex")),
            Some("doex")
        );
        assert_eq!(
            supported_launch_format(Path::new("STUDY.DXPX")),
            Some("dxpx")
        );
        assert_eq!(supported_launch_format(Path::new("secret.txt")), None);
        assert_eq!(supported_launch_format(Path::new("noext")), None);
    }

    #[test]
    fn export_filename_sanitization_and_filters() {
        assert_eq!(
            sanitize_export_filename("../../evil:name?.xlsx"),
            "evil_name_.xlsx"
        );
        assert_eq!(file_filter_for("report.docx").map(|x| x.1), Some("docx"));
        assert_eq!(file_filter_for("chart.PNG").map(|x| x.1), Some("png"));
        assert_eq!(file_filter_for("study.doex").map(|x| x.1), Some("doex"));
    }
}

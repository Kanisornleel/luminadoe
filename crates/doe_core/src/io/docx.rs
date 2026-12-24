//! Pure-Rust, zero-dependency publication-ready HTML5 & Microsoft Word (`.docx` OOXML)
//! bilingual (English / Thai) DOE & ANOVA report generator.

use crate::anova::{AlertSeverity, AnovaReport, AnovaRow};
use crate::error::DoeResult;
use crate::io::xlsx::escape_xml;
use crate::io::zip::ZipWriter;
use crate::transform::transform_lhs_label;
use crate::types::{DesignTable, FactorType, FactorValue, SumOfSquaresType};

/// Report language selection for HTML and Word (`.docx`) publication exports.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReportLanguage {
    En,
    Th,
}

impl ReportLanguage {
    /// Parse `"th"` / `"TH"` as [`ReportLanguage::Th`], defaulting to [`ReportLanguage::En`].
    pub fn from_code(code: &str) -> Self {
        if code.trim().eq_ignore_ascii_case("th") {
            ReportLanguage::Th
        } else {
            ReportLanguage::En
        }
    }

    pub fn html_lang(self) -> &'static str {
        match self {
            ReportLanguage::En => "en",
            ReportLanguage::Th => "th",
        }
    }
}

// ============================================================================
// Bilingual Labels & Formatting Helpers
// ============================================================================

struct Labels {
    report_subtitle: &'static str,
    design_summary: &'static str,
    design_type: &'static str,
    factors_count: &'static str,
    responses_count: &'static str,
    total_runs: &'static str,
    active_runs: &'static str,
    blocks: &'static str,
    notes: &'static str,
    factors_heading: &'static str,
    responses_heading: &'static str,
    run_table_heading: &'static str,
    col_symbol: &'static str,
    col_name: &'static str,
    col_units: &'static str,
    col_type: &'static str,
    col_range_levels: &'static str,
    type_numeric: &'static str,
    type_categoric: &'static str,
    col_std: &'static str,
    col_run: &'static str,
    col_block: &'static str,
    col_point_type: &'static str,
    col_status: &'static str,
    col_note: &'static str,
    status_active: &'static str,
    status_ignored: &'static str,
    anova_report_prefix: &'static str,
    transform_label: &'static str,
    ss_type_label: &'static str,
    alpha_label: &'static str,
    obs_label: &'static str,
    anova_table_heading: &'static str,
    col_source: &'static str,
    col_ss: &'static str,
    col_df: &'static str,
    col_ms: &'static str,
    col_f: &'static str,
    col_p: &'static str,
    col_sig: &'static str,
    badge_significant: &'static str,
    badge_not_significant: &'static str,
    badge_aliased: &'static str,
    fit_stats_heading: &'static str,
    coefficients_heading: &'static str,
    col_factor: &'static str,
    col_estimate: &'static str,
    col_se: &'static str,
    col_t: &'static str,
    col_ci_low: &'static str,
    col_ci_high: &'static str,
    col_vif: &'static str,
    equations_heading: &'static str,
    coded_equation_label: &'static str,
    actual_equation_label: &'static str,
    aliases_heading: &'static str,
    alerts_heading: &'static str,
    sev_good: &'static str,
    sev_info: &'static str,
    sev_warning: &'static str,
    sev_critical: &'static str,
    no_reports_note: &'static str,
    footer_credit: &'static str,
}

fn labels_for(lang: ReportLanguage) -> Labels {
    match lang {
        ReportLanguage::En => Labels {
            report_subtitle: "Design of Experiments (DOE) & ANOVA Statistical Report",
            design_summary: "1. Design Summary",
            design_type: "Design Type",
            factors_count: "Factors",
            responses_count: "Responses",
            total_runs: "Total Runs",
            active_runs: "Active Runs",
            blocks: "Blocks",
            notes: "Study Notes",
            factors_heading: "Experimental Factors",
            responses_heading: "Responses",
            run_table_heading: "2. Experimental Run Table",
            col_symbol: "ID",
            col_name: "Name",
            col_units: "Units",
            col_type: "Type",
            col_range_levels: "Range / Levels",
            type_numeric: "Numeric",
            type_categoric: "Categoric",
            col_std: "Std",
            col_run: "Run",
            col_block: "Block",
            col_point_type: "Point Type",
            col_status: "Status",
            col_note: "Note",
            status_active: "Active",
            status_ignored: "Ignored",
            anova_report_prefix: "ANOVA Report",
            transform_label: "Transform",
            ss_type_label: "Sum of Squares",
            alpha_label: "Alpha (α)",
            obs_label: "Observations (N)",
            anova_table_heading: "ANOVA Table",
            col_source: "Source",
            col_ss: "Sum of Squares",
            col_df: "df",
            col_ms: "Mean Square",
            col_f: "F-value",
            col_p: "p-value",
            col_sig: "Significance",
            badge_significant: "Significant",
            badge_not_significant: "Not significant",
            badge_aliased: "Aliased",
            fit_stats_heading: "Fit Statistics",
            coefficients_heading: "Coefficients in Terms of Coded Factors",
            col_factor: "Factor",
            col_estimate: "Coeff. Estimate",
            col_se: "Std. Error",
            col_t: "t-value",
            col_ci_low: "95% CI Low",
            col_ci_high: "95% CI High",
            col_vif: "VIF",
            equations_heading: "Final Equations",
            coded_equation_label: "Final Equation in Terms of Coded Factors",
            actual_equation_label: "Final Equation in Terms of Actual Factors",
            aliases_heading: "Aliased Terms & Confounding Structure",
            alerts_heading: "Statistical Interpretation & Diagnostics",
            sev_good: "GOOD",
            sev_info: "INFO",
            sev_warning: "WARNING",
            sev_critical: "CRITICAL",
            no_reports_note: "No ANOVA analyses were included in this report.",
            footer_credit: "Generated by LuminaDOE — Pure-Rust DOE & ANOVA Statistical Engine",
        },
        ReportLanguage::Th => Labels {
            report_subtitle: "รายงานการออกแบบการทดลอง (DOE) และการวิเคราะห์ความแปรปรวน (ANOVA)",
            design_summary: "1. สรุปแผนการทดลอง (Design Summary)",
            design_type: "ชนิดแผนการทดลอง",
            factors_count: "จำนวนปัจจัย",
            responses_count: "จำนวนผลตอบสนอง",
            total_runs: "จำนวนการทดลองทั้งหมด",
            active_runs: "จำนวนการทดลองที่ใช้งาน",
            blocks: "จำนวนบล็อก",
            notes: "บันทึกการทดลอง",
            factors_heading: "ปัจจัยในการทดลอง (Experimental Factors)",
            responses_heading: "ค่าผลตอบสนอง (Responses)",
            run_table_heading: "2. ตารางการทดลอง (Experimental Run Table)",
            col_symbol: "รหัส",
            col_name: "ชื่อ",
            col_units: "หน่วย",
            col_type: "ชนิด",
            col_range_levels: "ช่วงค่า / ระดับ",
            type_numeric: "เชิงตัวเลข (Numeric)",
            type_categoric: "เชิงกลุ่ม (Categoric)",
            col_std: "Std",
            col_run: "Run",
            col_block: "บล็อก",
            col_point_type: "ชนิดจุด",
            col_status: "สถานะ",
            col_note: "หมายเหตุ",
            status_active: "ใช้งาน",
            status_ignored: "ไม่นำมาคำนวณ",
            anova_report_prefix: "รายงานผลการวิเคราะห์ ANOVA",
            transform_label: "การแปลงข้อมูล",
            ss_type_label: "ชนิดผลบวกกำลังสอง",
            alpha_label: "ระดับนัยสำคัญ (α)",
            obs_label: "จำนวนข้อมูล (N)",
            anova_table_heading: "ตารางวิเคราะห์ความแปรปรวน (ANOVA Table)",
            col_source: "แหล่งความแปรปรวน (Source)",
            col_ss: "Sum of Squares",
            col_df: "df",
            col_ms: "Mean Square",
            col_f: "F-value",
            col_p: "p-value",
            col_sig: "นัยสำคัญทางสถิติ",
            badge_significant: "มีนัยสำคัญ",
            badge_not_significant: "ไม่มีนัยสำคัญ",
            badge_aliased: "พ้องรูป (Aliased)",
            fit_stats_heading: "ค่าสถิติความเหมาะสมของแบบจำลอง (Fit Statistics)",
            coefficients_heading: "สัมประสิทธิ์ในรูปตัวแปรรหัส (Coefficients in Terms of Coded Factors)",
            col_factor: "ปัจจัย / พจน์",
            col_estimate: "ค่าสัมประสิทธิ์",
            col_se: "Std. Error",
            col_t: "t-value",
            col_ci_low: "95% CI ต่ำสุด",
            col_ci_high: "95% CI สูงสุด",
            col_vif: "VIF",
            equations_heading: "สมการทำนายผล (Final Equations)",
            coded_equation_label: "สมการในรูปตัวแปรรหัส (Coded Factors)",
            actual_equation_label: "สมการในรูปตัวแปรจริง (Actual Factors)",
            aliases_heading: "พจน์ที่พ้องรูป (Aliased Terms)",
            alerts_heading: "ข้อสรุปและคำแนะนำทางสถิติ (Statistical Interpretation)",
            sev_good: "ดี",
            sev_info: "ข้อมูล",
            sev_warning: "ข้อควรระวัง",
            sev_critical: "วิกฤต",
            no_reports_note: "ยังไม่มีรายงานการวิเคราะห์ ANOVA ในเอกสารนี้",
            footer_credit: "สร้างโดย LuminaDOE — โปรแกรมออกแบบการทดลองและวิเคราะห์ ANOVA",
        },
    }
}

fn escape_html(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for ch in input.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            c => out.push(c),
        }
    }
    out
}

fn fmt_num(val: f64, decimals: usize) -> String {
    if val.is_nan() {
        "—".to_string()
    } else if val.is_infinite() {
        if val.is_sign_positive() {
            "∞".to_string()
        } else {
            "-∞".to_string()
        }
    } else {
        let v = if val == 0.0 { 0.0 } else { val };
        format!("{:.*}", decimals, v)
    }
}

fn fmt_opt_num(val: Option<f64>, decimals: usize) -> String {
    match val {
        Some(v) => fmt_num(v, decimals),
        None => "—".to_string(),
    }
}

fn fmt_p_value(val: f64) -> String {
    if !val.is_finite() {
        "—".to_string()
    } else if val < 0.0001 {
        "< 0.0001".to_string()
    } else {
        format!("{:.4}", val)
    }
}

fn fmt_opt_p_value(val: Option<f64>) -> String {
    match val {
        Some(v) => fmt_p_value(v),
        None => "—".to_string(),
    }
}

fn fmt_compact_float(val: f64) -> String {
    if !val.is_finite() {
        "—".to_string()
    } else if (val - val.round()).abs() < 1e-9 && val.abs() < 1e12 {
        format!("{:.0}", val.round())
    } else {
        let s = format!("{:.4}", val);
        s.trim_end_matches('0').trim_end_matches('.').to_string()
    }
}

fn ss_type_text(ss: SumOfSquaresType) -> &'static str {
    match ss {
        SumOfSquaresType::TypeI => "Type I (Sequential)",
        SumOfSquaresType::TypeII => "Type II (Hierarchical)",
        SumOfSquaresType::TypeIII => "Type III (Partial)",
    }
}

fn collect_anova_rows<'a>(report: &'a AnovaReport) -> Vec<(&'a AnovaRow, bool)> {
    let mut rows: Vec<(&AnovaRow, bool)> = Vec::new();
    if let Some(ref b) = report.block_row {
        rows.push((b, false));
    }
    rows.push((&report.model_row, true));
    for tr in &report.term_rows {
        rows.push((tr, false));
    }
    if let Some(ref curv) = report.curvature_row {
        rows.push((curv, false));
    }
    rows.push((&report.residual_row, false));
    if let Some(ref lof) = report.lack_of_fit_row {
        rows.push((lof, false));
    }
    if let Some(ref pe) = report.pure_error_row {
        rows.push((pe, false));
    }
    rows.push((&report.total_row, true));
    rows
}

fn alert_message(alert: &crate::anova::InterpretationAlert, lang: ReportLanguage) -> &str {
    match lang {
        ReportLanguage::En => &alert.message_en,
        ReportLanguage::Th => &alert.message_th,
    }
}

fn severity_tag(sev: AlertSeverity, l: &Labels) -> &'static str {
    match sev {
        AlertSeverity::Good => l.sev_good,
        AlertSeverity::Info => l.sev_info,
        AlertSeverity::Warning => l.sev_warning,
        AlertSeverity::Critical => l.sev_critical,
    }
}

// ============================================================================
// Print-to-PDF HTML5 Publication Report Generator
// ============================================================================

const HTML_REPORT_CSS: &str = r#"
:root {
  --ink: #0f172a;
  --muted: #475569;
  --navy: #1e3a5f;
  --accent: #2563eb;
  --border: #cbd5e1;
  --border-soft: #e2e8f0;
  --surface: #f8fafc;
  --good-bg: #ecfdf5;
  --good-fg: #047857;
  --good-bd: #a7f3d0;
  --warn-bg: #fffbeb;
  --warn-fg: #b45309;
  --warn-bd: #fde68a;
  --crit-bg: #fef2f2;
  --crit-fg: #b91c1c;
  --crit-bd: #fecaca;
  --info-bg: #eff6ff;
  --info-fg: #1d4ed8;
  --info-bd: #bfdbfe;
}
* { box-sizing: border-box; }
body {
  margin: 0;
  padding: 28px 20px 48px;
  background: #f1f5f9;
  color: var(--ink);
  font-family: 'Inter', 'Sarabun', 'Noto Sans Thai', 'Segoe UI', system-ui, -apple-system, sans-serif;
  font-size: 13.5px;
  line-height: 1.55;
  -webkit-print-color-adjust: exact;
  print-color-adjust: exact;
}
.report-shell {
  max-width: 1020px;
  margin: 0 auto;
  background: #ffffff;
  border: 1px solid var(--border-soft);
  border-radius: 10px;
  padding: 36px 40px;
  box-shadow: 0 6px 24px rgba(15, 23, 42, 0.06);
}
header.doc-header {
  border-bottom: 2.5px solid var(--navy);
  padding-bottom: 18px;
  margin-bottom: 24px;
}
.brand-kicker {
  font-size: 11px;
  letter-spacing: 0.1em;
  text-transform: uppercase;
  color: var(--accent);
  font-weight: 700;
  margin-bottom: 4px;
}
h1.doc-title {
  margin: 0 0 6px;
  font-size: 24px;
  line-height: 1.25;
  color: var(--navy);
}
.doc-subtitle {
  margin: 0 0 14px;
  color: var(--muted);
  font-size: 13.5px;
}
.kpi-strip {
  display: flex;
  flex-wrap: wrap;
  gap: 10px;
}
.kpi-pill {
  background: var(--surface);
  border: 1px solid var(--border-soft);
  border-radius: 6px;
  padding: 6px 12px;
  font-size: 12px;
}
.kpi-pill strong {
  color: var(--navy);
  margin-left: 4px;
}
.notes-box {
  margin-top: 12px;
  padding: 10px 14px;
  background: var(--surface);
  border-left: 3px solid var(--accent);
  border-radius: 4px;
  color: var(--muted);
  font-size: 13px;
}
h2.section-title {
  margin: 26px 0 12px;
  padding-bottom: 6px;
  border-bottom: 1.5px solid var(--border);
  color: var(--navy);
  font-size: 17px;
  break-after: avoid;
}
h3.subsection-title {
  margin: 18px 0 8px;
  color: var(--ink);
  font-size: 14px;
  font-weight: 700;
  break-after: avoid;
}
.table-wrap {
  overflow-x: auto;
  margin-bottom: 16px;
  break-inside: avoid;
}
table {
  width: 100%;
  border-collapse: collapse;
  font-size: 12.5px;
  font-variant-numeric: tabular-nums;
}
thead th {
  background: var(--navy);
  color: #ffffff;
  font-weight: 600;
  text-align: left;
  padding: 7px 9px;
  border: 1px solid var(--navy);
  white-space: nowrap;
}
thead th.num, tbody td.num {
  text-align: right;
  font-family: 'JetBrains Mono', 'Consolas', 'SFMono-Regular', monospace;
  font-size: 12px;
}
tbody td {
  padding: 6px 9px;
  border-bottom: 1px solid var(--border-soft);
  border-left: 1px solid var(--border-soft);
  border-right: 1px solid var(--border-soft);
  vertical-align: top;
}
tbody tr:nth-child(even) { background: #fafcff; }
tbody tr.row-strong td {
  font-weight: 700;
  background: #f1f5f9;
  border-top: 1.5px solid var(--border);
  border-bottom: 1.5px solid var(--border);
}
tbody tr.row-ignored td {
  color: #94a3b8;
  text-decoration: line-through;
  background: #fafafa;
}
.badge {
  display: inline-block;
  padding: 2px 8px;
  border-radius: 999px;
  font-size: 11px;
  font-weight: 600;
  white-space: nowrap;
}
.badge-sig { background: var(--good-bg); color: var(--good-fg); border: 1px solid var(--good-bd); }
.badge-ns { background: #f1f5f9; color: var(--muted); border: 1px solid var(--border-soft); }
.badge-alias { background: var(--warn-bg); color: var(--warn-fg); border: 1px solid var(--warn-bd); }
.badge-ignored { background: #fee2e2; color: #b91c1c; border: 1px solid #fecaca; text-decoration: none; }
.fit-grid {
  display: grid;
  grid-template-columns: repeat(4, minmax(0, 1fr));
  gap: 8px;
  margin-bottom: 16px;
  break-inside: avoid;
}
.fit-card {
  border: 1px solid var(--border-soft);
  background: var(--surface);
  border-radius: 6px;
  padding: 8px 10px;
}
.fit-card .fit-k {
  font-size: 11px;
  color: var(--muted);
}
.fit-card .fit-v {
  font-size: 14px;
  font-weight: 700;
  color: var(--navy);
  font-family: 'JetBrains Mono', 'Consolas', monospace;
}
.eq-box {
  background: var(--surface);
  border: 1px solid var(--border-soft);
  border-left: 3.5px solid var(--accent);
  border-radius: 6px;
  padding: 10px 14px;
  margin-bottom: 10px;
  break-inside: avoid;
}
.eq-label {
  font-size: 11.5px;
  font-weight: 700;
  color: var(--navy);
  margin-bottom: 4px;
}
.eq-formula {
  font-family: 'JetBrains Mono', 'Consolas', 'SFMono-Regular', monospace;
  font-size: 12.5px;
  color: var(--ink);
  word-break: break-word;
}
.alert-list {
  display: flex;
  flex-direction: column;
  gap: 8px;
  margin-bottom: 16px;
}
.alert-item {
  border-radius: 6px;
  padding: 9px 12px;
  border: 1px solid;
  font-size: 13px;
  break-inside: avoid;
}
.alert-good { background: var(--good-bg); border-color: var(--good-bd); color: #065f46; }
.alert-info { background: var(--info-bg); border-color: var(--info-bd); color: #1e40af; }
.alert-warning { background: var(--warn-bg); border-color: var(--warn-bd); color: #92400e; }
.alert-critical { background: var(--crit-bg); border-color: var(--crit-bd); color: #991b1b; }
.alert-sev {
  display: inline-block;
  font-size: 10.5px;
  font-weight: 700;
  letter-spacing: 0.05em;
  margin-right: 8px;
  padding: 1px 6px;
  border-radius: 4px;
  background: rgba(255, 255, 255, 0.7);
}
.response-section {
  margin-top: 28px;
  padding-top: 8px;
}
.meta-row {
  display: flex;
  flex-wrap: wrap;
  gap: 14px;
  margin-bottom: 12px;
  font-size: 12.5px;
  color: var(--muted);
}
.meta-row strong { color: var(--ink); }
footer.doc-footer {
  margin-top: 32px;
  padding-top: 12px;
  border-top: 1px solid var(--border-soft);
  font-size: 11.5px;
  color: var(--muted);
  text-align: center;
}
@media print {
  @page { size: A4; margin: 16mm 14mm; }
  body { background: #ffffff; padding: 0; font-size: 11pt; }
  .report-shell {
    max-width: none;
    border: none;
    border-radius: 0;
    box-shadow: none;
    padding: 0;
  }
  .response-section {
    page-break-before: always;
    break-before: page;
    margin-top: 0;
  }
  .table-wrap { overflow: visible; break-inside: auto; }
  tr { break-inside: avoid; }
  thead { display: table-header-group; }
}
"#;

/// Generate a self-contained, print-to-PDF-ready HTML5 publication report in English or Thai.
pub fn generate_html_report(
    table: &DesignTable,
    reports: &[AnovaReport],
    lang: ReportLanguage,
) -> String {
    let l = labels_for(lang);
    let active_runs = table.rows.iter().filter(|r| !r.ignored).count();
    let title = if table.name.trim().is_empty() {
        "LuminaDOE Study"
    } else {
        table.name.trim()
    };

    let mut html = String::with_capacity(16_384);
    html.push_str("<!DOCTYPE html>\n");
    html.push_str(&format!(
        "<html lang=\"{}\">\n<head>\n<meta charset=\"UTF-8\">\n<meta name=\"viewport\" content=\"width=device-width, initial-scale=1.0\">\n",
        lang.html_lang()
    ));
    html.push_str(&format!(
        "<title>{} — LuminaDOE</title>\n<style>{}</style>\n</head>\n<body>\n<main class=\"report-shell\">\n",
        escape_html(title),
        HTML_REPORT_CSS
    ));

    // Header
    html.push_str("<header class=\"doc-header\">\n");
    html.push_str("<div class=\"brand-kicker\">LuminaDOE Statistical Report</div>\n");
    html.push_str(&format!(
        "<h1 class=\"doc-title\">{}</h1>\n",
        escape_html(title)
    ));
    html.push_str(&format!(
        "<p class=\"doc-subtitle\">{}</p>\n",
        escape_html(l.report_subtitle)
    ));
    html.push_str("<div class=\"kpi-strip\">");
    html.push_str(&format!(
        "<span class=\"kpi-pill\">{}<strong>{}</strong></span>",
        escape_html(l.design_type),
        escape_html(table.kind.as_str())
    ));
    html.push_str(&format!(
        "<span class=\"kpi-pill\">{}<strong>{}</strong></span>",
        escape_html(l.factors_count),
        table.factors.len()
    ));
    html.push_str(&format!(
        "<span class=\"kpi-pill\">{}<strong>{}</strong></span>",
        escape_html(l.responses_count),
        table.responses.len()
    ));
    html.push_str(&format!(
        "<span class=\"kpi-pill\">{}<strong>{}</strong></span>",
        escape_html(l.total_runs),
        table.rows.len()
    ));
    html.push_str(&format!(
        "<span class=\"kpi-pill\">{}<strong>{}</strong></span>",
        escape_html(l.active_runs),
        active_runs
    ));
    html.push_str(&format!(
        "<span class=\"kpi-pill\">{}<strong>{}</strong></span>",
        escape_html(l.blocks),
        table.num_blocks()
    ));
    html.push_str("</div>\n");

    if !table.notes.trim().is_empty() {
        html.push_str(&format!(
            "<div class=\"notes-box\"><strong>{}:</strong> {}</div>\n",
            escape_html(l.notes),
            escape_html(table.notes.trim())
        ));
    }
    html.push_str("</header>\n");

    // Section 1: Design Summary
    html.push_str(&format!(
        "<section>\n<h2 class=\"section-title\">{}</h2>\n",
        escape_html(l.design_summary)
    ));

    // Factors table
    html.push_str(&format!(
        "<h3 class=\"subsection-title\">{}</h3>\n<div class=\"table-wrap\"><table>\n<thead><tr><th>{}</th><th>{}</th><th>{}</th><th>{}</th><th>{}</th></tr></thead>\n<tbody>\n",
        escape_html(l.factors_heading),
        escape_html(l.col_symbol),
        escape_html(l.col_name),
        escape_html(l.col_units),
        escape_html(l.col_type),
        escape_html(l.col_range_levels),
    ));
    for f in &table.factors {
        let (ft_label, range_str) = match &f.kind {
            FactorType::Numeric { low, high } => (
                l.type_numeric,
                format!("{} .. {}", fmt_compact_float(*low), fmt_compact_float(*high)),
            ),
            FactorType::Categoric { levels } => (l.type_categoric, levels.join(", ")),
        };
        html.push_str(&format!(
            "<tr><td><strong>{}</strong></td><td>{}</td><td>{}</td><td>{}</td><td>{}</td></tr>\n",
            escape_html(&f.id),
            escape_html(&f.name),
            escape_html(if f.units.is_empty() { "—" } else { &f.units }),
            escape_html(ft_label),
            escape_html(&range_str),
        ));
    }
    html.push_str("</tbody></table></div>\n");

    // Responses table
    html.push_str(&format!(
        "<h3 class=\"subsection-title\">{}</h3>\n<div class=\"table-wrap\"><table>\n<thead><tr><th>{}</th><th>{}</th><th>{}</th></tr></thead>\n<tbody>\n",
        escape_html(l.responses_heading),
        escape_html(l.col_symbol),
        escape_html(l.col_name),
        escape_html(l.col_units),
    ));
    for r in &table.responses {
        html.push_str(&format!(
            "<tr><td><strong>{}</strong></td><td>{}</td><td>{}</td></tr>\n",
            escape_html(&r.id),
            escape_html(&r.name),
            escape_html(if r.units.is_empty() { "—" } else { &r.units }),
        ));
    }
    html.push_str("</tbody></table></div>\n</section>\n");

    // Section 2: Run Table
    html.push_str(&format!(
        "<section>\n<h2 class=\"section-title\">{}</h2>\n<div class=\"table-wrap\"><table>\n<thead><tr><th class=\"num\">{}</th><th class=\"num\">{}</th><th class=\"num\">{}</th><th>{}</th>",
        escape_html(l.run_table_heading),
        escape_html(l.col_std),
        escape_html(l.col_run),
        escape_html(l.col_block),
        escape_html(l.col_point_type),
    ));
    for f in &table.factors {
        let cls = if f.is_numeric() { " class=\"num\"" } else { "" };
        let hdr = if f.name.trim().is_empty() {
            f.id.clone()
        } else {
            format!("{}: {}", f.id, f.name)
        };
        html.push_str(&format!("<th{}>{}</th>", cls, escape_html(&hdr)));
    }
    for r in &table.responses {
        let hdr = if r.name.trim().is_empty() {
            r.id.clone()
        } else {
            format!("{}: {}", r.id, r.name)
        };
        html.push_str(&format!("<th class=\"num\">{}</th>", escape_html(&hdr)));
    }
    html.push_str(&format!(
        "<th>{}</th><th>{}</th></tr></thead>\n<tbody>\n",
        escape_html(l.col_status),
        escape_html(l.col_note),
    ));

    for row in &table.rows {
        let tr_cls = if row.ignored {
            " class=\"row-ignored\""
        } else {
            ""
        };
        html.push_str(&format!(
            "<tr{}><td class=\"num\">{}</td><td class=\"num\">{}</td><td class=\"num\">{}</td><td>{}</td>",
            tr_cls,
            row.std_order,
            row.run_order,
            row.block,
            escape_html(row.point_type.as_str()),
        ));
        for fi in 0..table.factors.len() {
            match row.factors.get(fi) {
                Some(FactorValue::Numeric(v)) => {
                    html.push_str(&format!("<td class=\"num\">{}</td>", fmt_compact_float(*v)));
                }
                Some(FactorValue::Categoric(s)) => {
                    html.push_str(&format!("<td>{}</td>", escape_html(s)));
                }
                None => html.push_str("<td>—</td>"),
            }
        }
        for ri in 0..table.responses.len() {
            match row.responses.get(ri).copied().flatten() {
                Some(v) => html.push_str(&format!("<td class=\"num\">{}</td>", fmt_num(v, 4))),
                None => html.push_str("<td class=\"num\">—</td>"),
            }
        }
        let status_cell = if row.ignored {
            format!(
                "<span class=\"badge badge-ignored\">{}</span>",
                escape_html(l.status_ignored)
            )
        } else {
            escape_html(l.status_active)
        };
        html.push_str(&format!(
            "<td>{}</td><td>{}</td></tr>\n",
            status_cell,
            escape_html(&row.note)
        ));
    }
    html.push_str("</tbody></table></div>\n</section>\n");

    // Section 3+: Per-Response ANOVA Reports
    if reports.is_empty() {
        html.push_str(&format!(
            "<p class=\"notes-box\">{}</p>\n",
            escape_html(l.no_reports_note)
        ));
    }

    for (idx, report) in reports.iter().enumerate() {
        let resp_title = if report.response_units.trim().is_empty() {
            format!(
                "{}. {}: {}",
                idx + 3,
                l.anova_report_prefix,
                report.response_name
            )
        } else {
            format!(
                "{}. {}: {} ({})",
                idx + 3,
                l.anova_report_prefix,
                report.response_name,
                report.response_units
            )
        };

        html.push_str("<section class=\"response-section\">\n");
        html.push_str(&format!(
            "<h2 class=\"section-title\">{}</h2>\n",
            escape_html(&resp_title)
        ));
        html.push_str("<div class=\"meta-row\">");
        html.push_str(&format!(
            "<span>{}: <strong>{}</strong></span>",
            escape_html(l.transform_label),
            escape_html(&transform_lhs_label(&report.response_name, report.transform))
        ));
        html.push_str(&format!(
            "<span>{}: <strong>{}</strong></span>",
            escape_html(l.ss_type_label),
            escape_html(ss_type_text(report.ss_type))
        ));
        html.push_str(&format!(
            "<span>{}: <strong>{:.2}</strong></span>",
            escape_html(l.alpha_label),
            report.alpha
        ));
        html.push_str(&format!(
            "<span>{}: <strong>{}</strong></span>",
            escape_html(l.obs_label),
            report.n_obs
        ));
        html.push_str("</div>\n");

        // ANOVA Table
        html.push_str(&format!(
            "<h3 class=\"subsection-title\">{}</h3>\n<div class=\"table-wrap\"><table>\n<thead><tr><th>{}</th><th class=\"num\">{}</th><th class=\"num\">{}</th><th class=\"num\">{}</th><th class=\"num\">{}</th><th class=\"num\">{}</th><th>{}</th></tr></thead>\n<tbody>\n",
            escape_html(l.anova_table_heading),
            escape_html(l.col_source),
            escape_html(l.col_ss),
            escape_html(l.col_df),
            escape_html(l.col_ms),
            escape_html(l.col_f),
            escape_html(l.col_p),
            escape_html(l.col_sig),
        ));
        for (row, is_strong) in collect_anova_rows(report) {
            let cls = if is_strong { " class=\"row-strong\"" } else { "" };
            let badge = if row.is_aliased {
                format!(
                    "<span class=\"badge badge-alias\">{}</span>",
                    escape_html(l.badge_aliased)
                )
            } else if row.significant {
                format!(
                    "<span class=\"badge badge-sig\">{}</span>",
                    escape_html(l.badge_significant)
                )
            } else if row.p_value.is_some() {
                format!(
                    "<span class=\"badge badge-ns\">{}</span>",
                    escape_html(l.badge_not_significant)
                )
            } else {
                String::new()
            };

            html.push_str(&format!(
                "<tr{}><td>{}</td><td class=\"num\">{}</td><td class=\"num\">{}</td><td class=\"num\">{}</td><td class=\"num\">{}</td><td class=\"num\">{}</td><td>{}</td></tr>\n",
                cls,
                escape_html(&row.source),
                fmt_num(row.ss, 4),
                row.df,
                fmt_num(row.ms, 4),
                fmt_opt_num(row.f_value, 4),
                fmt_opt_p_value(row.p_value),
                badge,
            ));
        }
        html.push_str("</tbody></table></div>\n");

        // Fit Statistics
        let fs = &report.fit_stats;
        html.push_str(&format!(
            "<h3 class=\"subsection-title\">{}</h3>\n<div class=\"fit-grid\">\n",
            escape_html(l.fit_stats_heading)
        ));
        let stats: [(&str, String); 12] = [
            ("Std. Dev.", fmt_num(fs.std_dev, 4)),
            ("Mean", fmt_num(fs.mean, 4)),
            ("C.V. %", fmt_num(fs.cv_percent, 2)),
            ("R²", fmt_num(fs.r_squared, 4)),
            ("Adjusted R²", fmt_num(fs.adj_r_squared, 4)),
            ("Predicted R²", fmt_num(fs.pred_r_squared, 4)),
            ("PRESS", fmt_num(fs.press, 4)),
            ("Adeq Precision", fmt_num(fs.adeq_precision, 4)),
            ("Log-Likelihood", fmt_num(fs.log_likelihood, 4)),
            ("AIC", fmt_num(fs.aic, 2)),
            ("AICc", fmt_num(fs.aicc, 2)),
            ("BIC", fmt_num(fs.bic, 2)),
        ];
        for (k, v) in stats {
            html.push_str(&format!(
                "<div class=\"fit-card\"><div class=\"fit-k\">{}</div><div class=\"fit-v\">{}</div></div>\n",
                escape_html(k),
                escape_html(&v)
            ));
        }
        html.push_str("</div>\n");

        // Coefficients Table
        html.push_str(&format!(
            "<h3 class=\"subsection-title\">{}</h3>\n<div class=\"table-wrap\"><table>\n<thead><tr><th>{}</th><th class=\"num\">{}</th><th class=\"num\">{}</th><th class=\"num\">{}</th><th class=\"num\">{}</th><th class=\"num\">{}</th><th class=\"num\">{}</th><th class=\"num\">{}</th><th class=\"num\">{}</th></tr></thead>\n<tbody>\n",
            escape_html(l.coefficients_heading),
            escape_html(l.col_factor),
            escape_html(l.col_estimate),
            escape_html(l.col_df),
            escape_html(l.col_se),
            escape_html(l.col_t),
            escape_html(l.col_p),
            escape_html(l.col_ci_low),
            escape_html(l.col_ci_high),
            escape_html(l.col_vif),
        ));
        for c in &report.coefficients {
            let label = if c.is_aliased {
                format!("{} ({})", c.label, l.badge_aliased)
            } else {
                c.label.clone()
            };
            html.push_str(&format!(
                "<tr><td>{}</td><td class=\"num\">{}</td><td class=\"num\">{}</td><td class=\"num\">{}</td><td class=\"num\">{}</td><td class=\"num\">{}</td><td class=\"num\">{}</td><td class=\"num\">{}</td><td class=\"num\">{}</td></tr>\n",
                escape_html(&label),
                fmt_num(c.estimate, 4),
                c.df,
                fmt_num(c.std_error, 4),
                fmt_num(c.t_value, 4),
                fmt_p_value(c.p_value),
                fmt_num(c.ci_low, 4),
                fmt_num(c.ci_high, 4),
                fmt_opt_num(c.vif, 2),
            ));
        }
        html.push_str("</tbody></table></div>\n");

        // Equations
        html.push_str(&format!(
            "<h3 class=\"subsection-title\">{}</h3>\n",
            escape_html(l.equations_heading)
        ));
        html.push_str(&format!(
            "<div class=\"eq-box\"><div class=\"eq-label\">{}</div><div class=\"eq-formula\">{}</div></div>\n",
            escape_html(l.coded_equation_label),
            escape_html(&report.coded_equation)
        ));
        for eq in &report.actual_equations {
            let eq_lbl = if eq.categoric_condition.trim().is_empty() {
                l.actual_equation_label.to_string()
            } else {
                format!("{} [{}]", l.actual_equation_label, eq.categoric_condition)
            };
            html.push_str(&format!(
                "<div class=\"eq-box\"><div class=\"eq-label\">{}</div><div class=\"eq-formula\">{}</div></div>\n",
                escape_html(&eq_lbl),
                escape_html(&eq.equation)
            ));
        }

        // Alias relations
        if !report.alias_relations.is_empty() {
            html.push_str(&format!(
                "<h3 class=\"subsection-title\">{}</h3>\n<div class=\"eq-box\"><div class=\"eq-formula\">",
                escape_html(l.aliases_heading)
            ));
            for (i, rel) in report.alias_relations.iter().enumerate() {
                if i > 0 {
                    html.push_str("<br/>");
                }
                html.push_str(&escape_html(rel));
            }
            html.push_str("</div></div>\n");
        }

        // Interpretation Alerts
        if !report.alerts.is_empty() {
            html.push_str(&format!(
                "<h3 class=\"subsection-title\">{}</h3>\n<div class=\"alert-list\">\n",
                escape_html(l.alerts_heading)
            ));
            for alert in &report.alerts {
                let sev_cls = match alert.severity {
                    AlertSeverity::Good => "alert-good",
                    AlertSeverity::Info => "alert-info",
                    AlertSeverity::Warning => "alert-warning",
                    AlertSeverity::Critical => "alert-critical",
                };
                html.push_str(&format!(
                    "<div class=\"alert-item {}\"><span class=\"alert-sev\">{}</span>{}</div>\n",
                    sev_cls,
                    escape_html(severity_tag(alert.severity, &l)),
                    escape_html(alert_message(alert, lang))
                ));
            }
            html.push_str("</div>\n");
        }

        html.push_str("</section>\n");
    }

    html.push_str(&format!(
        "<footer class=\"doc-footer\">{}</footer>\n</main>\n</body>\n</html>\n",
        escape_html(l.footer_credit)
    ));
    html
}

// ============================================================================
// Pure-Rust OOXML Word (`.docx`) Generator
// ============================================================================

fn build_docx_content_types_xml() -> &'static str {
    concat!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>"#,
        r#"<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">"#,
        r#"<Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>"#,
        r#"<Default Extension="xml" ContentType="application/xml"/>"#,
        r#"<Override PartName="/word/document.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/>"#,
        r#"<Override PartName="/word/styles.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.styles+xml"/>"#,
        r#"</Types>"#
    )
}

fn build_docx_root_rels_xml() -> &'static str {
    concat!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>"#,
        r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">"#,
        r#"<Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="word/document.xml"/>"#,
        r#"</Relationships>"#
    )
}

fn build_docx_document_rels_xml() -> &'static str {
    concat!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>"#,
        r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">"#,
        r#"<Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/styles" Target="styles.xml"/>"#,
        r#"</Relationships>"#
    )
}

fn build_docx_styles_xml() -> &'static str {
    concat!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>"#,
        r#"<w:styles xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">"#,
        r#"<w:docDefaults>"#,
        r#"<w:rPrDefault><w:rPr>"#,
        r#"<w:rFonts w:ascii="Calibri" w:hAnsi="Calibri" w:cs="Sarabun"/>"#,
        r#"<w:sz w:val="20"/><w:szCs w:val="20"/>"#,
        r#"<w:color w:val="0F172A"/>"#,
        r#"</w:rPr></w:rPrDefault>"#,
        r#"<w:pPrDefault><w:pPr><w:spacing w:after="80" w:line="260" w:lineRule="auto"/></w:pPr></w:pPrDefault>"#,
        r#"</w:docDefaults>"#,
        r#"<w:style w:type="paragraph" w:default="1" w:styleId="Normal">"#,
        r#"<w:name w:val="Normal"/>"#,
        r#"</w:style>"#,
        r#"<w:style w:type="paragraph" w:styleId="Title">"#,
        r#"<w:name w:val="Title"/>"#,
        r#"<w:basedOn w:val="Normal"/>"#,
        r#"<w:pPr><w:spacing w:before="0" w:after="80"/><w:pBdr><w:bottom w:val="single" w:sz="12" w:space="6" w:color="1E3A5F"/></w:pBdr></w:pPr>"#,
        r#"<w:rPr><w:b/><w:bCs/><w:color w:val="1E3A5F"/><w:sz w:val="34"/><w:szCs w:val="34"/></w:rPr>"#,
        r#"</w:style>"#,
        r#"<w:style w:type="paragraph" w:styleId="Subtitle">"#,
        r#"<w:name w:val="Subtitle"/>"#,
        r#"<w:basedOn w:val="Normal"/>"#,
        r#"<w:pPr><w:spacing w:before="40" w:after="160"/></w:pPr>"#,
        r#"<w:rPr><w:color w:val="475569"/><w:sz w:val="21"/><w:szCs w:val="21"/></w:rPr>"#,
        r#"</w:style>"#,
        r#"<w:style w:type="paragraph" w:styleId="Heading1">"#,
        r#"<w:name w:val="heading 1"/>"#,
        r#"<w:basedOn w:val="Normal"/>"#,
        r#"<w:pPr><w:keepNext/><w:spacing w:before="220" w:after="100"/><w:pBdr><w:bottom w:val="single" w:sz="6" w:space="4" w:color="CBD5E1"/></w:pBdr></w:pPr>"#,
        r#"<w:rPr><w:b/><w:bCs/><w:color w:val="1E3A5F"/><w:sz w:val="26"/><w:szCs w:val="26"/></w:rPr>"#,
        r#"</w:style>"#,
        r#"<w:style w:type="paragraph" w:styleId="Heading2">"#,
        r#"<w:name w:val="heading 2"/>"#,
        r#"<w:basedOn w:val="Normal"/>"#,
        r#"<w:pPr><w:keepNext/><w:spacing w:before="160" w:after="70"/></w:pPr>"#,
        r#"<w:rPr><w:b/><w:bCs/><w:color w:val="0F172A"/><w:sz w:val="22"/><w:szCs w:val="22"/></w:rPr>"#,
        r#"</w:style>"#,
        r#"<w:style w:type="paragraph" w:styleId="Equation">"#,
        r#"<w:name w:val="Equation"/>"#,
        r#"<w:basedOn w:val="Normal"/>"#,
        r#"<w:pPr><w:spacing w:before="60" w:after="80"/><w:ind w:left="140" w:right="140"/><w:shd w:val="clear" w:color="auto" w:fill="F8FAFC"/><w:pBdr><w:left w:val="single" w:sz="18" w:space="8" w:color="2563EB"/><w:top w:val="single" w:sz="4" w:space="4" w:color="E2E8F0"/><w:bottom w:val="single" w:sz="4" w:space="4" w:color="E2E8F0"/><w:right w:val="single" w:sz="4" w:space="8" w:color="E2E8F0"/></w:pBdr></w:pPr>"#,
        r#"<w:rPr><w:rFonts w:ascii="Consolas" w:hAnsi="Consolas" w:cs="Sarabun"/><w:sz w:val="19"/><w:szCs w:val="19"/></w:rPr>"#,
        r#"</w:style>"#,
        r#"</w:styles>"#
    )
}

struct DocxBodyBuilder {
    xml: String,
}

#[derive(Clone, Copy)]
struct DocxCellStyle<'a> {
    bold: bool,
    right_align: bool,
    fill_hex: Option<&'a str>,
    text_color_hex: Option<&'a str>,
    font_half_pts: u16,
}

impl DocxBodyBuilder {
    fn new() -> Self {
        Self {
            xml: String::with_capacity(16_384),
        }
    }

    fn push_styled_paragraph(&mut self, style_id: &str, text: &str) {
        self.xml.push_str(&format!(
            r#"<w:p><w:pPr><w:pStyle w:val="{}"/></w:pPr><w:r><w:t xml:space="preserve">{}</w:t></w:r></w:p>"#,
            style_id,
            escape_xml(text)
        ));
    }

    fn push_labeled_paragraph(&mut self, label: &str, value: &str) {
        self.xml.push_str(r#"<w:p><w:r><w:rPr><w:b/><w:bCs/><w:color w:val="1E3A5F"/></w:rPr><w:t xml:space="preserve">"#);
        self.xml.push_str(&escape_xml(label));
        self.xml.push_str(r#": </w:t></w:r><w:r><w:t xml:space="preserve">"#);
        self.xml.push_str(&escape_xml(value));
        self.xml.push_str(r#"</w:t></w:r></w:p>"#);
    }

    fn push_page_break(&mut self) {
        self.xml
            .push_str(r#"<w:p><w:r><w:br w:type="page"/></w:r></w:p>"#);
    }

    fn push_equation_box(&mut self, label: &str, formula: &str) {
        self.xml.push_str(
            r#"<w:p><w:pPr><w:pStyle w:val="Equation"/></w:pPr><w:r><w:rPr><w:b/><w:bCs/><w:color w:val="1E3A5F"/></w:rPr><w:t xml:space="preserve">"#,
        );
        self.xml.push_str(&escape_xml(label));
        self.xml.push_str(r#"</w:t></w:r><w:r><w:br/></w:r><w:r><w:t xml:space="preserve">"#);
        self.xml.push_str(&escape_xml(formula));
        self.xml.push_str(r#"</w:t></w:r></w:p>"#);
    }

    fn push_alert_box(&mut self, sev: AlertSeverity, tag: &str, message: &str) {
        let (fill, border, text_color) = match sev {
            AlertSeverity::Good => ("ECFDF5", "10B981", "065F46"),
            AlertSeverity::Info => ("EFF6FF", "3B82F6", "1E40AF"),
            AlertSeverity::Warning => ("FFFBEB", "F59E0B", "92400E"),
            AlertSeverity::Critical => ("FEF2F2", "EF4444", "991B1B"),
        };
        self.xml.push_str(&format!(
            r#"<w:p><w:pPr><w:spacing w:before="50" w:after="70"/><w:ind w:left="120" w:right="120"/><w:shd w:val="clear" w:color="auto" w:fill="{}"/><w:pBdr><w:left w:val="single" w:sz="18" w:space="8" w:color="{}"/><w:top w:val="single" w:sz="4" w:space="4" w:color="{}"/><w:bottom w:val="single" w:sz="4" w:space="4" w:color="{}"/><w:right w:val="single" w:sz="4" w:space="8" w:color="{}"/></w:pBdr></w:pPr><w:r><w:rPr><w:b/><w:bCs/><w:color w:val="{}"/><w:sz w:val="18"/><w:szCs w:val="18"/></w:rPr><w:t xml:space="preserve">[{}] </w:t></w:r><w:r><w:rPr><w:color w:val="{}"/><w:sz w:val="19"/><w:szCs w:val="19"/></w:rPr><w:t xml:space="preserve">{}</w:t></w:r></w:p>"#,
            fill,
            border,
            border,
            border,
            border,
            text_color,
            escape_xml(tag),
            text_color,
            escape_xml(message)
        ));
    }

    fn push_table(
        &mut self,
        headers: &[(&str, bool)],
        rows: &[Vec<(String, DocxCellStyle<'_>)>],
        header_font_half_pts: u16,
    ) {
        let ncols = headers.len().max(1);
        // A4 printable width = 11906 - 2*1134 = 9638 twips
        let col_w = 9638usize / ncols;

        self.xml.push_str(
            r#"<w:tbl><w:tblPr><w:tblW w:w="5000" w:type="pct"/><w:tblBorders><w:top w:val="single" w:sz="6" w:space="0" w:color="1E3A5F"/><w:left w:val="single" w:sz="4" w:space="0" w:color="CBD5E1"/><w:bottom w:val="single" w:sz="8" w:space="0" w:color="64748B"/><w:right w:val="single" w:sz="4" w:space="0" w:color="CBD5E1"/><w:insideH w:val="single" w:sz="4" w:space="0" w:color="E2E8F0"/><w:insideV w:val="single" w:sz="4" w:space="0" w:color="E2E8F0"/></w:tblBorders><w:tblCellMar><w:top w:w="65" w:type="dxa"/><w:left w:w="90" w:type="dxa"/><w:bottom w:w="65" w:type="dxa"/><w:right w:w="90" w:type="dxa"/></w:tblCellMar></w:tblPr>"#,
        );

        self.xml.push_str("<w:tblGrid>");
        for _ in 0..ncols {
            self.xml
                .push_str(&format!(r#"<w:gridCol w:w="{}"/>"#, col_w));
        }
        self.xml.push_str("</w:tblGrid>");

        // Header row
        self.xml
            .push_str("<w:tr><w:trPr><w:tblHeader/><w:cantSplit/></w:trPr>");
        for &(text, right_align) in headers {
            self.push_cell(
                text,
                DocxCellStyle {
                    bold: true,
                    right_align,
                    fill_hex: Some("1E3A5F"),
                    text_color_hex: Some("FFFFFF"),
                    font_half_pts: header_font_half_pts,
                },
            );
        }
        self.xml.push_str("</w:tr>");

        // Data rows
        for row in rows {
            self.xml.push_str("<w:tr><w:trPr><w:cantSplit/></w:trPr>");
            for (text, style) in row {
                self.push_cell(text, *style);
            }
            // Pad short rows cleanly so Word table grid always stays valid
            for _ in row.len()..ncols {
                self.push_cell(
                    "",
                    DocxCellStyle {
                        bold: false,
                        right_align: false,
                        fill_hex: None,
                        text_color_hex: None,
                        font_half_pts: header_font_half_pts,
                    },
                );
            }
            self.xml.push_str("</w:tr>");
        }

        self.xml.push_str("</w:tbl>");
        // Small spacer paragraph after tables for clean Word spacing
        self.xml
            .push_str(r#"<w:p><w:pPr><w:spacing w:before="0" w:after="60"/></w:pPr></w:p>"#);
    }

    fn push_cell(&mut self, text: &str, style: DocxCellStyle<'_>) {
        self.xml.push_str("<w:tc><w:tcPr><w:vAlign w:val=\"center\"/>");
        if let Some(fill) = style.fill_hex {
            self.xml.push_str(&format!(
                r#"<w:shd w:val="clear" w:color="auto" w:fill="{}"/>"#,
                fill
            ));
        }
        self.xml.push_str("</w:tcPr><w:p><w:pPr><w:spacing w:before=\"0\" w:after=\"0\"/>");
        if style.right_align {
            self.xml.push_str(r#"<w:jc w:val="right"/>"#);
        }
        self.xml.push_str("</w:pPr><w:r><w:rPr>");
        if style.bold {
            self.xml.push_str("<w:b/><w:bCs/>");
        }
        if let Some(color) = style.text_color_hex {
            self.xml
                .push_str(&format!(r#"<w:color w:val="{}"/>"#, color));
        }
        self.xml.push_str(&format!(
            r#"<w:sz w:val="{0}"/><w:szCs w:val="{0}"/>"#,
            style.font_half_pts
        ));
        self.xml.push_str(r#"</w:rPr><w:t xml:space="preserve">"#);
        self.xml.push_str(&escape_xml(text));
        self.xml.push_str("</w:t></w:r></w:p></w:tc>");
    }

    fn into_document_xml(self) -> String {
        let mut doc = String::with_capacity(self.xml.len() + 512);
        doc.push_str(r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>"#);
        doc.push_str(
            r#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body>"#,
        );
        doc.push_str(&self.xml);
        // A4 page size (11906 x 16838 twips) with 20mm margins (1134 twips)
        doc.push_str(
            r#"<w:sectPr><w:pgSz w:w="11906" w:h="16838"/><w:pgMar w:top="1134" w:right="1134" w:bottom="1134" w:left="1134" w:header="708" w:footer="708" w:gutter="0"/></w:sectPr>"#,
        );
        doc.push_str("</w:body></w:document>");
        doc
    }
}

/// Generate a valid Microsoft Word (`.docx` OOXML) publication report in English or Thai.
pub fn generate_docx_report(
    table: &DesignTable,
    reports: &[AnovaReport],
    lang: ReportLanguage,
) -> DoeResult<Vec<u8>> {
    let l = labels_for(lang);
    let active_runs = table.rows.iter().filter(|r| !r.ignored).count();
    let title = if table.name.trim().is_empty() {
        "LuminaDOE Study"
    } else {
        table.name.trim()
    };

    let mut body = DocxBodyBuilder::new();
    body.push_styled_paragraph("Title", title);
    body.push_styled_paragraph("Subtitle", l.report_subtitle);

    let meta_summary = format!(
        "{}: {}  |  {}: {}  |  {}: {}  |  {}: {} ({}: {})  |  {}: {}",
        l.design_type,
        table.kind.as_str(),
        l.factors_count,
        table.factors.len(),
        l.responses_count,
        table.responses.len(),
        l.total_runs,
        table.rows.len(),
        l.active_runs,
        active_runs,
        l.blocks,
        table.num_blocks()
    );
    body.push_styled_paragraph("Normal", &meta_summary);
    if !table.notes.trim().is_empty() {
        body.push_labeled_paragraph(l.notes, table.notes.trim());
    }

    // 1. Design Summary
    body.push_styled_paragraph("Heading1", l.design_summary);

    // Factors table
    body.push_styled_paragraph("Heading2", l.factors_heading);
    let mut factor_rows = Vec::with_capacity(table.factors.len());
    for (idx, f) in table.factors.iter().enumerate() {
        let fill = if idx % 2 == 1 { Some("F8FAFC") } else { None };
        let (ft_label, range_str) = match &f.kind {
            FactorType::Numeric { low, high } => (
                l.type_numeric.to_string(),
                format!("{} .. {}", fmt_compact_float(*low), fmt_compact_float(*high)),
            ),
            FactorType::Categoric { levels } => (l.type_categoric.to_string(), levels.join(", ")),
        };
        let cell_plain = DocxCellStyle {
            bold: false,
            right_align: false,
            fill_hex: fill,
            text_color_hex: None,
            font_half_pts: 18,
        };
        let cell_id = DocxCellStyle {
            bold: true,
            ..cell_plain
        };
        factor_rows.push(vec![
            (f.id.clone(), cell_id),
            (f.name.clone(), cell_plain),
            (
                if f.units.is_empty() {
                    "—".to_string()
                } else {
                    f.units.clone()
                },
                cell_plain,
            ),
            (ft_label, cell_plain),
            (range_str, cell_plain),
        ]);
    }
    body.push_table(
        &[
            (l.col_symbol, false),
            (l.col_name, false),
            (l.col_units, false),
            (l.col_type, false),
            (l.col_range_levels, false),
        ],
        &factor_rows,
        18,
    );

    // Responses table
    body.push_styled_paragraph("Heading2", l.responses_heading);
    let mut resp_rows = Vec::with_capacity(table.responses.len());
    for (idx, r) in table.responses.iter().enumerate() {
        let fill = if idx % 2 == 1 { Some("F8FAFC") } else { None };
        let cell_plain = DocxCellStyle {
            bold: false,
            right_align: false,
            fill_hex: fill,
            text_color_hex: None,
            font_half_pts: 18,
        };
        let cell_id = DocxCellStyle {
            bold: true,
            ..cell_plain
        };
        resp_rows.push(vec![
            (r.id.clone(), cell_id),
            (r.name.clone(), cell_plain),
            (
                if r.units.is_empty() {
                    "—".to_string()
                } else {
                    r.units.clone()
                },
                cell_plain,
            ),
        ]);
    }
    body.push_table(
        &[
            (l.col_symbol, false),
            (l.col_name, false),
            (l.col_units, false),
        ],
        &resp_rows,
        18,
    );

    // 2. Experimental Run Table
    body.push_styled_paragraph("Heading1", l.run_table_heading);
    let mut run_header_owned: Vec<(String, bool)> = vec![
        (l.col_std.to_string(), true),
        (l.col_run.to_string(), true),
        (l.col_block.to_string(), true),
        (l.col_point_type.to_string(), false),
    ];
    for f in &table.factors {
        let h = if table.factors.len() <= 4 && !f.name.trim().is_empty() {
            format!("{}: {}", f.id, f.name.trim())
        } else {
            f.id.clone()
        };
        run_header_owned.push((h, f.is_numeric()));
    }
    for r in &table.responses {
        let h = if r.name.trim().is_empty() {
            r.id.clone()
        } else {
            r.name.clone()
        };
        run_header_owned.push((h, true));
    }
    run_header_owned.push((l.col_status.to_string(), false));

    let run_headers: Vec<(&str, bool)> = run_header_owned
        .iter()
        .map(|(s, r)| (s.as_str(), *r))
        .collect();

    let run_font: u16 = if run_headers.len() > 9 { 15 } else { 17 };
    let mut run_table_rows = Vec::with_capacity(table.rows.len());
    for (idx, row) in table.rows.iter().enumerate() {
        let fill = if row.ignored {
            Some("FEF2F2")
        } else if idx % 2 == 1 {
            Some("F8FAFC")
        } else {
            None
        };
        let color = if row.ignored { Some("94A3B8") } else { None };
        let st_num = DocxCellStyle {
            bold: false,
            right_align: true,
            fill_hex: fill,
            text_color_hex: color,
            font_half_pts: run_font,
        };
        let st_txt = DocxCellStyle {
            right_align: false,
            ..st_num
        };

        let mut cells = Vec::with_capacity(run_headers.len());
        cells.push((row.std_order.to_string(), st_num));
        cells.push((row.run_order.to_string(), st_num));
        cells.push((row.block.to_string(), st_num));
        cells.push((row.point_type.as_str().to_string(), st_txt));
        for fi in 0..table.factors.len() {
            match row.factors.get(fi) {
                Some(FactorValue::Numeric(v)) => cells.push((fmt_compact_float(*v), st_num)),
                Some(FactorValue::Categoric(s)) => cells.push((s.clone(), st_txt)),
                None => cells.push(("—".to_string(), st_txt)),
            }
        }
        for ri in 0..table.responses.len() {
            match row.responses.get(ri).copied().flatten() {
                Some(v) => cells.push((fmt_num(v, 4), st_num)),
                None => cells.push(("—".to_string(), st_num)),
            }
        }
        cells.push((
            if row.ignored {
                l.status_ignored.to_string()
            } else {
                l.status_active.to_string()
            },
            st_txt,
        ));
        run_table_rows.push(cells);
    }
    body.push_table(&run_headers, &run_table_rows, run_font);

    // 3+. Per-Response ANOVA Reports
    if reports.is_empty() {
        body.push_styled_paragraph("Normal", l.no_reports_note);
    }

    for (idx, report) in reports.iter().enumerate() {
        body.push_page_break();

        let resp_heading = if report.response_units.trim().is_empty() {
            format!(
                "{}. {}: {}",
                idx + 3,
                l.anova_report_prefix,
                report.response_name
            )
        } else {
            format!(
                "{}. {}: {} ({})",
                idx + 3,
                l.anova_report_prefix,
                report.response_name,
                report.response_units
            )
        };
        body.push_styled_paragraph("Heading1", &resp_heading);

        let meta_line = format!(
            "{}: {}  |  {}: {}  |  {}: {:.2}  |  {}: {}",
            l.transform_label,
            transform_lhs_label(&report.response_name, report.transform),
            l.ss_type_label,
            ss_type_text(report.ss_type),
            l.alpha_label,
            report.alpha,
            l.obs_label,
            report.n_obs
        );
        body.push_styled_paragraph("Normal", &meta_line);

        // ANOVA Table
        body.push_styled_paragraph("Heading2", l.anova_table_heading);
        let collected = collect_anova_rows(report);
        let mut anova_rows = Vec::with_capacity(collected.len());
        for (i, (row, is_strong)) in collected.into_iter().enumerate() {
            let fill = if is_strong {
                Some("EEF2F7")
            } else if i % 2 == 1 {
                Some("F8FAFC")
            } else {
                None
            };
            let st_txt = DocxCellStyle {
                bold: is_strong,
                right_align: false,
                fill_hex: fill,
                text_color_hex: None,
                font_half_pts: 17,
            };
            let st_num = DocxCellStyle {
                right_align: true,
                ..st_txt
            };
            let (sig_text, sig_style) = if row.is_aliased {
                (
                    l.badge_aliased.to_string(),
                    DocxCellStyle {
                        bold: true,
                        right_align: false,
                        fill_hex: Some("FFFBEB"),
                        text_color_hex: Some("B45309"),
                        font_half_pts: 17,
                    },
                )
            } else if row.significant {
                (
                    l.badge_significant.to_string(),
                    DocxCellStyle {
                        bold: true,
                        right_align: false,
                        fill_hex: Some("ECFDF5"),
                        text_color_hex: Some("047857"),
                        font_half_pts: 17,
                    },
                )
            } else if row.p_value.is_some() {
                (
                    l.badge_not_significant.to_string(),
                    DocxCellStyle {
                        bold: false,
                        right_align: false,
                        fill_hex: fill,
                        text_color_hex: Some("64748B"),
                        font_half_pts: 17,
                    },
                )
            } else {
                (String::new(), st_txt)
            };

            anova_rows.push(vec![
                (row.source.clone(), st_txt),
                (fmt_num(row.ss, 4), st_num),
                (row.df.to_string(), st_num),
                (fmt_num(row.ms, 4), st_num),
                (fmt_opt_num(row.f_value, 4), st_num),
                (fmt_opt_p_value(row.p_value), st_num),
                (sig_text, sig_style),
            ]);
        }
        body.push_table(
            &[
                (l.col_source, false),
                (l.col_ss, true),
                (l.col_df, true),
                (l.col_ms, true),
                (l.col_f, true),
                (l.col_p, true),
                (l.col_sig, false),
            ],
            &anova_rows,
            17,
        );

        // Fit Statistics (4-column paired summary table)
        body.push_styled_paragraph("Heading2", l.fit_stats_heading);
        let fs = &report.fit_stats;
        let fit_pairs: [(&str, String, &str, String); 6] = [
            ("Std. Dev.", fmt_num(fs.std_dev, 4), "R²", fmt_num(fs.r_squared, 4)),
            ("Mean", fmt_num(fs.mean, 4), "Adjusted R²", fmt_num(fs.adj_r_squared, 4)),
            ("C.V. %", fmt_num(fs.cv_percent, 2), "Predicted R²", fmt_num(fs.pred_r_squared, 4)),
            ("PRESS", fmt_num(fs.press, 4), "Adeq Precision", fmt_num(fs.adeq_precision, 4)),
            ("Log-Likelihood", fmt_num(fs.log_likelihood, 4), "AIC", fmt_num(fs.aic, 2)),
            ("AICc", fmt_num(fs.aicc, 2), "BIC", fmt_num(fs.bic, 2)),
        ];
        let mut fit_rows = Vec::with_capacity(6);
        for (i, (k1, v1, k2, v2)) in fit_pairs.into_iter().enumerate() {
            let fill = if i % 2 == 1 { Some("F8FAFC") } else { None };
            let st_k = DocxCellStyle {
                bold: true,
                right_align: false,
                fill_hex: fill,
                text_color_hex: Some("1E3A5F"),
                font_half_pts: 18,
            };
            let st_v = DocxCellStyle {
                bold: false,
                right_align: true,
                fill_hex: fill,
                text_color_hex: None,
                font_half_pts: 18,
            };
            fit_rows.push(vec![
                (k1.to_string(), st_k),
                (v1, st_v),
                (k2.to_string(), st_k),
                (v2, st_v),
            ]);
        }
        body.push_table(
            &[
                ("Metric", false),
                ("Value", true),
                ("Metric", false),
                ("Value", true),
            ],
            &fit_rows,
            18,
        );

        // Coded Coefficients Table
        body.push_styled_paragraph("Heading2", l.coefficients_heading);
        let mut coeff_rows = Vec::with_capacity(report.coefficients.len());
        for (i, c) in report.coefficients.iter().enumerate() {
            let fill = if i % 2 == 1 { Some("F8FAFC") } else { None };
            let st_txt = DocxCellStyle {
                bold: false,
                right_align: false,
                fill_hex: fill,
                text_color_hex: None,
                font_half_pts: 16,
            };
            let st_num = DocxCellStyle {
                right_align: true,
                ..st_txt
            };
            let label = if c.is_aliased {
                format!("{} ({})", c.label, l.badge_aliased)
            } else {
                c.label.clone()
            };
            coeff_rows.push(vec![
                (label, st_txt),
                (fmt_num(c.estimate, 4), st_num),
                (c.df.to_string(), st_num),
                (fmt_num(c.std_error, 4), st_num),
                (fmt_num(c.t_value, 4), st_num),
                (fmt_p_value(c.p_value), st_num),
                (fmt_num(c.ci_low, 4), st_num),
                (fmt_num(c.ci_high, 4), st_num),
                (fmt_opt_num(c.vif, 2), st_num),
            ]);
        }
        body.push_table(
            &[
                (l.col_factor, false),
                (l.col_estimate, true),
                (l.col_df, true),
                (l.col_se, true),
                (l.col_t, true),
                (l.col_p, true),
                (l.col_ci_low, true),
                (l.col_ci_high, true),
                (l.col_vif, true),
            ],
            &coeff_rows,
            16,
        );

        // Final Equations
        body.push_styled_paragraph("Heading2", l.equations_heading);
        body.push_equation_box(l.coded_equation_label, &report.coded_equation);
        for eq in &report.actual_equations {
            let eq_lbl = if eq.categoric_condition.trim().is_empty() {
                l.actual_equation_label.to_string()
            } else {
                format!("{} [{}]", l.actual_equation_label, eq.categoric_condition)
            };
            body.push_equation_box(&eq_lbl, &eq.equation);
        }

        // Alias Relations
        if !report.alias_relations.is_empty() {
            body.push_styled_paragraph("Heading2", l.aliases_heading);
            for rel in &report.alias_relations {
                body.push_styled_paragraph("Equation", rel);
            }
        }

        // Interpretation Alerts
        if !report.alerts.is_empty() {
            body.push_styled_paragraph("Heading2", l.alerts_heading);
            for alert in &report.alerts {
                body.push_alert_box(
                    alert.severity,
                    severity_tag(alert.severity, &l),
                    alert_message(alert, lang),
                );
            }
        }
    }

    let doc_xml = body.into_document_xml();

    let mut zw = ZipWriter::new();
    zw.add_text_file("[Content_Types].xml", build_docx_content_types_xml());
    zw.add_text_file("_rels/.rels", build_docx_root_rels_xml());
    zw.add_text_file("word/_rels/document.xml.rels", build_docx_document_rels_xml());
    zw.add_text_file("word/styles.xml", build_docx_styles_xml());
    zw.add_text_file("word/document.xml", &doc_xml);

    Ok(zw.finish())
}

// ============================================================================
// Unit Tests
// ============================================================================

#[cfg(test)]
mod tests {
    use super::*;
    use crate::anova::analyze_anova;
    use crate::coding::generate_terms_for_order;
    use crate::io::dxpx::parse_xml;
    use crate::io::zip::ZipReader;
    use crate::types::{
        AnalysisConfig, DesignKind, FactorDef, ModelOrder, PointType, ResponseDef, RunRow,
    };

    fn fixture_ccd_design_and_report() -> (DesignTable, AnovaReport) {
        let factors = vec![
            FactorDef::numeric("A", "Temp <C>", "°C", 70.0, 90.0),
            FactorDef::numeric("B", "Time & Hold", "min", 20.0, 40.0),
        ];
        let responses = vec![ResponseDef::new("R1", "Yield", "%")];
        // Quadratic surface with strong signal + replicated centers
        let pts: &[(f64, f64, PointType, f64)] = &[
            (70.0, 20.0, PointType::Factorial, 76.5),
            (90.0, 20.0, PointType::Factorial, 82.1),
            (70.0, 40.0, PointType::Factorial, 79.0),
            (90.0, 40.0, PointType::Factorial, 88.4),
            (65.86, 30.0, PointType::Axial, 74.8),
            (94.14, 30.0, PointType::Axial, 85.2),
            (80.0, 15.86, PointType::Axial, 77.9),
            (80.0, 44.14, PointType::Axial, 83.7),
            (80.0, 30.0, PointType::Center, 89.2),
            (80.0, 30.0, PointType::Center, 89.8),
            (80.0, 30.0, PointType::Center, 89.5),
            (80.0, 30.0, PointType::Center, 89.1),
        ];

        let rows: Vec<RunRow> = pts
            .iter()
            .enumerate()
            .map(|(i, &(a, b, pt, y))| RunRow {
                std_order: i + 1,
                run_order: i + 1,
                block: 1,
                point_type: pt,
                factors: vec![FactorValue::Numeric(a), FactorValue::Numeric(b)],
                responses: vec![Some(y)],
                ignored: false,
                note: if i == 0 {
                    "Baseline <check & verify>".to_string()
                } else {
                    String::new()
                },
            })
            .collect();

        let table = DesignTable {
            name: "Extraction CCD & Optimization".to_string(),
            kind: DesignKind::CentralComposite,
            factors,
            responses,
            rows,
            notes: "Tested with <script>safe</script> escaping".to_string(),
        };

        let terms = generate_terms_for_order(&table.factors, ModelOrder::Quadratic);
        let cfg = AnalysisConfig::new(0, terms);
        let report = analyze_anova(&table, &cfg).unwrap();
        (table, report)
    }

    #[test]
    fn html_report_english_and_thai_complete_and_escaped() {
        let (table, report) = fixture_ccd_design_and_report();

        let html_en = generate_html_report(&table, &[report.clone()], ReportLanguage::En);
        assert!(html_en.starts_with("<!DOCTYPE html>"));
        assert!(html_en.contains(r#"<html lang="en">"#));
        assert!(html_en.contains("@media print"));
        assert!(html_en.contains("ANOVA Table"));
        assert!(html_en.contains("Fit Statistics"));
        assert!(html_en.contains("Coefficients in Terms of Coded Factors"));
        assert!(html_en.contains("Final Equation in Terms of Coded Factors"));
        assert!(html_en.contains("Final Equation in Terms of Actual Factors"));
        assert!(html_en.contains("Adeq Precision"));
        assert!(html_en.contains("Significant"));
        // Verify HTML escaping prevented raw script tag injection
        assert!(!html_en.contains("<script>safe</script>"));
        assert!(html_en.contains("&lt;script&gt;safe&lt;/script&gt;"));

        let html_th = generate_html_report(&table, &[report], ReportLanguage::Th);
        assert!(html_th.contains(r#"<html lang="th">"#));
        assert!(html_th.contains("สรุปแผนการทดลอง"));
        assert!(html_th.contains("ตารางวิเคราะห์ความแปรปรวน"));
        assert!(html_th.contains("สมการในรูปตัวแปรรหัส"));
        assert!(html_th.contains("สมการในรูปตัวแปรจริง"));
        assert!(html_th.contains("มีนัยสำคัญ"));
        // Thai alert message included
        assert!(html_th.contains("แบบจำลองมีนัยสำคัญทางสถิติ"));
    }

    #[test]
    fn docx_report_valid_ooxml_structure_en_and_th() {
        let (table, report) = fixture_ccd_design_and_report();

        for lang in [ReportLanguage::En, ReportLanguage::Th] {
            let docx_bytes = generate_docx_report(&table, &[report.clone()], lang).unwrap();
            let zr = ZipReader::from_bytes(&docx_bytes).unwrap();

            for part in [
                "[Content_Types].xml",
                "_rels/.rels",
                "word/_rels/document.xml.rels",
                "word/styles.xml",
                "word/document.xml",
            ] {
                assert!(zr.contains(part), "Missing DOCX part {}", part);
                let xml = zr.read_file_string(part).unwrap();
                assert!(
                    parse_xml(&xml).is_ok(),
                    "DOCX part {} is not valid well-formed XML",
                    part
                );
            }

            let doc_xml = zr.read_file_string("word/document.xml").unwrap();
            assert!(doc_xml.contains("<w:tbl>"));
            assert!(doc_xml.contains("<w:tblHeader/>"));
            assert!(doc_xml.contains("w:val=\"Heading1\""));
            assert!(doc_xml.contains("w:val=\"Equation\""));
            assert!(doc_xml.contains("Extraction CCD &amp; Optimization"));
            assert!(doc_xml.contains("Adeq Precision"));
            assert!(doc_xml.contains(&escape_xml(&report.coded_equation)));

            match lang {
                ReportLanguage::En => {
                    assert!(doc_xml.contains("ANOVA Table"));
                    assert!(doc_xml.contains("Model is statistically significant"));
                }
                ReportLanguage::Th => {
                    assert!(doc_xml.contains("ตารางวิเคราะห์ความแปรปรวน"));
                    assert!(doc_xml.contains("แบบจำลองมีนัยสำคัญทางสถิติ"));
                }
            }
        }
    }

    #[test]
    fn empty_reports_still_produce_valid_html_and_docx() {
        let (table, _) = fixture_ccd_design_and_report();
        let html = generate_html_report(&table, &[], ReportLanguage::En);
        assert!(html.contains("No ANOVA analyses were included"));

        let docx = generate_docx_report(&table, &[], ReportLanguage::Th).unwrap();
        let zr = ZipReader::from_bytes(&docx).unwrap();
        let doc_xml = zr.read_file_string("word/document.xml").unwrap();
        assert!(parse_xml(&doc_xml).is_ok());
        assert!(doc_xml.contains("ยังไม่มีรายงานการวิเคราะห์ ANOVA"));
    }
}

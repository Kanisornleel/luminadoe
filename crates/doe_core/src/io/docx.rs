//! Pure-Rust, zero-dependency publication-ready HTML5 & Microsoft Word (`.docx` OOXML)
//! bilingual (English / Thai) DOE & ANOVA report generator.

use std::fmt::Write as _;

use crate::anova::{AlertSeverity, AnovaReport, AnovaRow};
use crate::error::DoeResult;
use crate::io::xlsx::{write_usize, write_xml_escaped};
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

const HTML_SPECIAL_BYTE: [u8; 256] = {
    let mut lut = [0u8; 256];
    lut[b'&' as usize] = 1;
    lut[b'<' as usize] = 1;
    lut[b'>' as usize] = 1;
    lut[b'"' as usize] = 1;
    lut[b'\'' as usize] = 1;
    lut
};

#[inline]
fn write_html_escaped(input: &str, out: &mut String) {
    let bytes = input.as_bytes();
    let len = bytes.len();
    let mut chunk_start = 0usize;
    for (i, &b) in bytes.iter().enumerate() {
        if HTML_SPECIAL_BYTE[b as usize] != 0 {
            if i > chunk_start {
                out.push_str(&input[chunk_start..i]);
            }
            match b {
                b'&' => out.push_str("&amp;"),
                b'<' => out.push_str("&lt;"),
                b'>' => out.push_str("&gt;"),
                b'"' => out.push_str("&quot;"),
                b'\'' => out.push_str("&#39;"),
                _ => {}
            }
            chunk_start = i + 1;
        }
    }
    if chunk_start < len {
        out.push_str(&input[chunk_start..]);
    }
}

const DEC_DIGITS_LUT: &[u8; 200] = b"\
    0001020304050607080910111213141516171819\
    2021222324252627282930313233343536373839\
    4041424344454647484950515253545556575859\
    6061626364656667686970717273747576777879\
    8081828384858687888990919293949596979899";

/// Exact fast fixed-decimal formatter matching `write!(out, "{:.*}", decimals, v)` character-for-character.
/// Uses IEEE-754 `round_ties_even()` on scaled values when safely clear of half-way boundaries,
/// falling back to `std::fmt` on near-halfway or large-magnitude values.
#[inline]
fn write_fixed_decimals(v: f64, decimals: usize, trim_trailing: bool, out: &mut String) {
    let abs = v.abs();
    if (decimals == 2 || decimals == 4) && abs < 1e11 {
        let (scale_f, scale_u): (f64, u64) = if decimals == 4 {
            (10_000.0, 10_000)
        } else {
            (100.0, 100)
        };
        let scaled = abs * scale_f;
        if (scaled.fract() - 0.5).abs() >= 1e-8 {
            let rounded = scaled.round_ties_even() as u64;
            let int_part = rounded / scale_u;
            let frac_part = (rounded % scale_u) as usize;
            let mut buf = [0u8; 32];
            let mut end = buf.len();
            if decimals == 4 {
                let lo2 = (frac_part % 100) * 2;
                let hi2 = (frac_part / 100) * 2;
                end -= 4;
                buf[end] = DEC_DIGITS_LUT[hi2];
                buf[end + 1] = DEC_DIGITS_LUT[hi2 + 1];
                buf[end + 2] = DEC_DIGITS_LUT[lo2];
                buf[end + 3] = DEC_DIGITS_LUT[lo2 + 1];
            } else {
                let f2 = frac_part * 2;
                end -= 2;
                buf[end] = DEC_DIGITS_LUT[f2];
                buf[end + 1] = DEC_DIGITS_LUT[f2 + 1];
            }
            let mut tail = buf.len();
            if trim_trailing {
                while tail > end && buf[tail - 1] == b'0' {
                    tail -= 1;
                }
            }
            if tail > end {
                end -= 1;
                buf[end] = b'.';
            } else {
                // All fractional digits trimmed; drop decimal point
                tail = end;
            }
            let mut n = int_part;
            while n >= 100 {
                let r = ((n % 100) as usize) * 2;
                n /= 100;
                end -= 2;
                buf[end] = DEC_DIGITS_LUT[r];
                buf[end + 1] = DEC_DIGITS_LUT[r + 1];
            }
            if n >= 10 {
                let r = (n as usize) * 2;
                end -= 2;
                buf[end] = DEC_DIGITS_LUT[r];
                buf[end + 1] = DEC_DIGITS_LUT[r + 1];
            } else {
                end -= 1;
                buf[end] = b'0' + (n as u8);
            }
            if v.is_sign_negative() && rounded > 0 {
                end -= 1;
                buf[end] = b'-';
            }
            if let Ok(s) = std::str::from_utf8(&buf[end..tail]) {
                out.push_str(s);
            }
            return;
        }
    }
    let start_len = out.len();
    let _ = write!(out, "{:.*}", decimals, v);
    if trim_trailing {
        let mut end = out.len();
        let bytes = out.as_bytes();
        while end > start_len && bytes[end - 1] == b'0' {
            end -= 1;
        }
        if end > start_len && bytes[end - 1] == b'.' {
            end -= 1;
        }
        out.truncate(end);
    }
}

#[inline]
fn write_num(val: f64, decimals: usize, out: &mut String) {
    if val.is_nan() {
        out.push_str("—");
    } else if val.is_infinite() {
        if val.is_sign_positive() {
            out.push_str("∞");
        } else {
            out.push_str("-∞");
        }
    } else {
        let v = if val == 0.0 { 0.0 } else { val };
        write_fixed_decimals(v, decimals, false, out);
    }
}

#[inline]
fn write_opt_num(val: Option<f64>, decimals: usize, out: &mut String) {
    match val {
        Some(v) => write_num(v, decimals, out),
        None => out.push_str("—"),
    }
}

#[inline]
fn write_p_value_escaped(val: f64, out: &mut String) {
    if !val.is_finite() {
        out.push_str("—");
    } else if val < 0.0001 {
        out.push_str("&lt; 0.0001");
    } else {
        write_fixed_decimals(val, 4, false, out);
    }
}

#[inline]
fn write_opt_p_value_escaped(val: Option<f64>, out: &mut String) {
    match val {
        Some(v) => write_p_value_escaped(v, out),
        None => out.push_str("—"),
    }
}

#[inline]
fn write_compact_float(val: f64, out: &mut String) {
    if !val.is_finite() {
        out.push_str("—");
    } else if (val - val.round()).abs() < 1e-9 && val.abs() < 1e12 {
        let r = val.round();
        let n = if r == 0.0 { 0i64 } else { r as i64 };
        if n < 0 {
            out.push('-');
            write_usize(n.unsigned_abs() as usize, out);
        } else {
            write_usize(n as usize, out);
        }
    } else {
        write_fixed_decimals(val, 4, true, out);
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

    let run_cols = 6 + table.factors.len() + table.responses.len();
    let est_cap = 16_384 + table.rows.len() * run_cols * 32 + reports.len() * 8_192;
    let mut html = String::with_capacity(est_cap);

    html.push_str("<!DOCTYPE html>\n<html lang=\"");
    html.push_str(lang.html_lang());
    html.push_str("\">\n<head>\n<meta charset=\"UTF-8\">\n<meta name=\"viewport\" content=\"width=device-width, initial-scale=1.0\">\n<title>");
    write_html_escaped(title, &mut html);
    html.push_str(" — LuminaDOE</title>\n<style>");
    html.push_str(HTML_REPORT_CSS);
    html.push_str("</style>\n</head>\n<body>\n<main class=\"report-shell\">\n");

    // Header
    html.push_str("<header class=\"doc-header\">\n<div class=\"brand-kicker\">LuminaDOE Statistical Report</div>\n<h1 class=\"doc-title\">");
    write_html_escaped(title, &mut html);
    html.push_str("</h1>\n<p class=\"doc-subtitle\">");
    write_html_escaped(l.report_subtitle, &mut html);
    html.push_str("</p>\n<div class=\"kpi-strip\"><span class=\"kpi-pill\">");
    write_html_escaped(l.design_type, &mut html);
    html.push_str("<strong>");
    write_html_escaped(table.kind.as_str(), &mut html);
    html.push_str("</strong></span><span class=\"kpi-pill\">");
    write_html_escaped(l.factors_count, &mut html);
    html.push_str("<strong>");
    write_usize(table.factors.len(), &mut html);
    html.push_str("</strong></span><span class=\"kpi-pill\">");
    write_html_escaped(l.responses_count, &mut html);
    html.push_str("<strong>");
    write_usize(table.responses.len(), &mut html);
    html.push_str("</strong></span><span class=\"kpi-pill\">");
    write_html_escaped(l.total_runs, &mut html);
    html.push_str("<strong>");
    write_usize(table.rows.len(), &mut html);
    html.push_str("</strong></span><span class=\"kpi-pill\">");
    write_html_escaped(l.active_runs, &mut html);
    html.push_str("<strong>");
    write_usize(active_runs, &mut html);
    html.push_str("</strong></span><span class=\"kpi-pill\">");
    write_html_escaped(l.blocks, &mut html);
    html.push_str("<strong>");
    write_usize(table.num_blocks(), &mut html);
    html.push_str("</strong></span></div>\n");

    if !table.notes.trim().is_empty() {
        html.push_str("<div class=\"notes-box\"><strong>");
        write_html_escaped(l.notes, &mut html);
        html.push_str(":</strong> ");
        write_html_escaped(table.notes.trim(), &mut html);
        html.push_str("</div>\n");
    }
    html.push_str("</header>\n");

    // Section 1: Design Summary
    html.push_str("<section>\n<h2 class=\"section-title\">");
    write_html_escaped(l.design_summary, &mut html);
    html.push_str("</h2>\n");

    // Factors table
    html.push_str("<h3 class=\"subsection-title\">");
    write_html_escaped(l.factors_heading, &mut html);
    html.push_str("</h3>\n<div class=\"table-wrap\"><table>\n<thead><tr><th>");
    write_html_escaped(l.col_symbol, &mut html);
    html.push_str("</th><th>");
    write_html_escaped(l.col_name, &mut html);
    html.push_str("</th><th>");
    write_html_escaped(l.col_units, &mut html);
    html.push_str("</th><th>");
    write_html_escaped(l.col_type, &mut html);
    html.push_str("</th><th>");
    write_html_escaped(l.col_range_levels, &mut html);
    html.push_str("</th></tr></thead>\n<tbody>\n");
    for f in &table.factors {
        html.push_str("<tr><td><strong>");
        write_html_escaped(&f.id, &mut html);
        html.push_str("</strong></td><td>");
        write_html_escaped(&f.name, &mut html);
        html.push_str("</td><td>");
        write_html_escaped(if f.units.is_empty() { "—" } else { &f.units }, &mut html);
        html.push_str("</td><td>");
        match &f.kind {
            FactorType::Numeric { low, high } => {
                write_html_escaped(l.type_numeric, &mut html);
                html.push_str("</td><td>");
                write_compact_float(*low, &mut html);
                html.push_str(" .. ");
                write_compact_float(*high, &mut html);
            }
            FactorType::Categoric { levels } => {
                write_html_escaped(l.type_categoric, &mut html);
                html.push_str("</td><td>");
                for (li, lv) in levels.iter().enumerate() {
                    if li > 0 {
                        html.push_str(", ");
                    }
                    write_html_escaped(lv, &mut html);
                }
            }
        }
        html.push_str("</td></tr>\n");
    }
    html.push_str("</tbody></table></div>\n");

    // Responses table
    html.push_str("<h3 class=\"subsection-title\">");
    write_html_escaped(l.responses_heading, &mut html);
    html.push_str("</h3>\n<div class=\"table-wrap\"><table>\n<thead><tr><th>");
    write_html_escaped(l.col_symbol, &mut html);
    html.push_str("</th><th>");
    write_html_escaped(l.col_name, &mut html);
    html.push_str("</th><th>");
    write_html_escaped(l.col_units, &mut html);
    html.push_str("</th></tr></thead>\n<tbody>\n");
    for r in &table.responses {
        html.push_str("<tr><td><strong>");
        write_html_escaped(&r.id, &mut html);
        html.push_str("</strong></td><td>");
        write_html_escaped(&r.name, &mut html);
        html.push_str("</td><td>");
        write_html_escaped(if r.units.is_empty() { "—" } else { &r.units }, &mut html);
        html.push_str("</td></tr>\n");
    }
    html.push_str("</tbody></table></div>\n</section>\n");

    // Section 2: Run Table
    html.push_str("<section>\n<h2 class=\"section-title\">");
    write_html_escaped(l.run_table_heading, &mut html);
    html.push_str("</h2>\n<div class=\"table-wrap\"><table>\n<thead><tr><th class=\"num\">");
    write_html_escaped(l.col_std, &mut html);
    html.push_str("</th><th class=\"num\">");
    write_html_escaped(l.col_run, &mut html);
    html.push_str("</th><th class=\"num\">");
    write_html_escaped(l.col_block, &mut html);
    html.push_str("</th><th>");
    write_html_escaped(l.col_point_type, &mut html);
    html.push_str("</th>");
    for f in &table.factors {
        if f.is_numeric() {
            html.push_str("<th class=\"num\">");
        } else {
            html.push_str("<th>");
        }
        write_html_escaped(&f.id, &mut html);
        if !f.name.trim().is_empty() {
            html.push_str(": ");
            write_html_escaped(&f.name, &mut html);
        }
        html.push_str("</th>");
    }
    for r in &table.responses {
        html.push_str("<th class=\"num\">");
        write_html_escaped(&r.id, &mut html);
        if !r.name.trim().is_empty() {
            html.push_str(": ");
            write_html_escaped(&r.name, &mut html);
        }
        html.push_str("</th>");
    }
    html.push_str("<th>");
    write_html_escaped(l.col_status, &mut html);
    html.push_str("</th><th>");
    write_html_escaped(l.col_note, &mut html);
    html.push_str("</th></tr></thead>\n<tbody>\n");

    for row in &table.rows {
        if row.ignored {
            html.push_str("<tr class=\"row-ignored\"><td class=\"num\">");
        } else {
            html.push_str("<tr><td class=\"num\">");
        }
        write_usize(row.std_order, &mut html);
        html.push_str("</td><td class=\"num\">");
        write_usize(row.run_order, &mut html);
        html.push_str("</td><td class=\"num\">");
        write_usize(row.block, &mut html);
        html.push_str("</td><td>");
        write_html_escaped(row.point_type.as_str(), &mut html);
        html.push_str("</td>");
        for fi in 0..table.factors.len() {
            match row.factors.get(fi) {
                Some(FactorValue::Numeric(v)) => {
                    html.push_str("<td class=\"num\">");
                    write_compact_float(*v, &mut html);
                    html.push_str("</td>");
                }
                Some(FactorValue::Categoric(s)) => {
                    html.push_str("<td>");
                    write_html_escaped(s, &mut html);
                    html.push_str("</td>");
                }
                None => html.push_str("<td>—</td>"),
            }
        }
        for ri in 0..table.responses.len() {
            match row.responses.get(ri).copied().flatten() {
                Some(v) => {
                    html.push_str("<td class=\"num\">");
                    write_num(v, 4, &mut html);
                    html.push_str("</td>");
                }
                None => html.push_str("<td class=\"num\">—</td>"),
            }
        }
        if row.ignored {
            html.push_str("<td><span class=\"badge badge-ignored\">");
            write_html_escaped(l.status_ignored, &mut html);
            html.push_str("</span></td><td>");
        } else {
            html.push_str("<td>");
            write_html_escaped(l.status_active, &mut html);
            html.push_str("</td><td>");
        }
        write_html_escaped(&row.note, &mut html);
        html.push_str("</td></tr>\n");
    }
    html.push_str("</tbody></table></div>\n</section>\n");

    // Section 3+: Per-Response ANOVA Reports
    if reports.is_empty() {
        html.push_str("<p class=\"notes-box\">");
        write_html_escaped(l.no_reports_note, &mut html);
        html.push_str("</p>\n");
    }

    for (idx, report) in reports.iter().enumerate() {
        html.push_str("<section class=\"response-section\">\n<h2 class=\"section-title\">");
        write_usize(idx + 3, &mut html);
        html.push_str(". ");
        write_html_escaped(l.anova_report_prefix, &mut html);
        html.push_str(": ");
        write_html_escaped(&report.response_name, &mut html);
        if !report.response_units.trim().is_empty() {
            html.push_str(" (");
            write_html_escaped(&report.response_units, &mut html);
            html.push(')');
        }
        html.push_str("</h2>\n<div class=\"meta-row\"><span>");
        write_html_escaped(l.transform_label, &mut html);
        html.push_str(": <strong>");
        let lhs = transform_lhs_label(&report.response_name, report.transform);
        write_html_escaped(&lhs, &mut html);
        html.push_str("</strong></span><span>");
        write_html_escaped(l.ss_type_label, &mut html);
        html.push_str(": <strong>");
        write_html_escaped(ss_type_text(report.ss_type), &mut html);
        html.push_str("</strong></span><span>");
        write_html_escaped(l.alpha_label, &mut html);
        html.push_str(": <strong>");
        let _ = write!(html, "{:.2}", report.alpha);
        html.push_str("</strong></span><span>");
        write_html_escaped(l.obs_label, &mut html);
        html.push_str(": <strong>");
        write_usize(report.n_obs, &mut html);
        html.push_str("</strong></span></div>\n");

        // ANOVA Table
        html.push_str("<h3 class=\"subsection-title\">");
        write_html_escaped(l.anova_table_heading, &mut html);
        html.push_str("</h3>\n<div class=\"table-wrap\"><table>\n<thead><tr><th>");
        write_html_escaped(l.col_source, &mut html);
        html.push_str("</th><th class=\"num\">");
        write_html_escaped(l.col_ss, &mut html);
        html.push_str("</th><th class=\"num\">");
        write_html_escaped(l.col_df, &mut html);
        html.push_str("</th><th class=\"num\">");
        write_html_escaped(l.col_ms, &mut html);
        html.push_str("</th><th class=\"num\">");
        write_html_escaped(l.col_f, &mut html);
        html.push_str("</th><th class=\"num\">");
        write_html_escaped(l.col_p, &mut html);
        html.push_str("</th><th>");
        write_html_escaped(l.col_sig, &mut html);
        html.push_str("</th></tr></thead>\n<tbody>\n");
        for (row, is_strong) in collect_anova_rows(report) {
            if is_strong {
                html.push_str("<tr class=\"row-strong\"><td>");
            } else {
                html.push_str("<tr><td>");
            }
            write_html_escaped(&row.source, &mut html);
            html.push_str("</td><td class=\"num\">");
            write_num(row.ss, 4, &mut html);
            html.push_str("</td><td class=\"num\">");
            write_usize(row.df, &mut html);
            html.push_str("</td><td class=\"num\">");
            write_num(row.ms, 4, &mut html);
            html.push_str("</td><td class=\"num\">");
            write_opt_num(row.f_value, 4, &mut html);
            html.push_str("</td><td class=\"num\">");
            write_opt_p_value_escaped(row.p_value, &mut html);
            html.push_str("</td><td>");
            if row.is_aliased {
                html.push_str("<span class=\"badge badge-alias\">");
                write_html_escaped(l.badge_aliased, &mut html);
                html.push_str("</span>");
            } else if row.significant {
                html.push_str("<span class=\"badge badge-sig\">");
                write_html_escaped(l.badge_significant, &mut html);
                html.push_str("</span>");
            } else if row.p_value.is_some() {
                html.push_str("<span class=\"badge badge-ns\">");
                write_html_escaped(l.badge_not_significant, &mut html);
                html.push_str("</span>");
            }
            html.push_str("</td></tr>\n");
        }
        html.push_str("</tbody></table></div>\n");

        // Fit Statistics
        let fs = &report.fit_stats;
        html.push_str("<h3 class=\"subsection-title\">");
        write_html_escaped(l.fit_stats_heading, &mut html);
        html.push_str("</h3>\n<div class=\"fit-grid\">\n");
        let stats: [(&str, f64, usize); 12] = [
            ("Std. Dev.", fs.std_dev, 4),
            ("Mean", fs.mean, 4),
            ("C.V. %", fs.cv_percent, 2),
            ("R²", fs.r_squared, 4),
            ("Adjusted R²", fs.adj_r_squared, 4),
            ("Predicted R²", fs.pred_r_squared, 4),
            ("PRESS", fs.press, 4),
            ("Adeq Precision", fs.adeq_precision, 4),
            ("Log-Likelihood", fs.log_likelihood, 4),
            ("AIC", fs.aic, 2),
            ("AICc", fs.aicc, 2),
            ("BIC", fs.bic, 2),
        ];
        for (k, v, dec) in stats {
            html.push_str("<div class=\"fit-card\"><div class=\"fit-k\">");
            write_html_escaped(k, &mut html);
            html.push_str("</div><div class=\"fit-v\">");
            write_num(v, dec, &mut html);
            html.push_str("</div></div>\n");
        }
        html.push_str("</div>\n");

        // Coefficients Table
        html.push_str("<h3 class=\"subsection-title\">");
        write_html_escaped(l.coefficients_heading, &mut html);
        html.push_str("</h3>\n<div class=\"table-wrap\"><table>\n<thead><tr><th>");
        write_html_escaped(l.col_factor, &mut html);
        html.push_str("</th><th class=\"num\">");
        write_html_escaped(l.col_estimate, &mut html);
        html.push_str("</th><th class=\"num\">");
        write_html_escaped(l.col_df, &mut html);
        html.push_str("</th><th class=\"num\">");
        write_html_escaped(l.col_se, &mut html);
        html.push_str("</th><th class=\"num\">");
        write_html_escaped(l.col_t, &mut html);
        html.push_str("</th><th class=\"num\">");
        write_html_escaped(l.col_p, &mut html);
        html.push_str("</th><th class=\"num\">");
        write_html_escaped(l.col_ci_low, &mut html);
        html.push_str("</th><th class=\"num\">");
        write_html_escaped(l.col_ci_high, &mut html);
        html.push_str("</th><th class=\"num\">");
        write_html_escaped(l.col_vif, &mut html);
        html.push_str("</th></tr></thead>\n<tbody>\n");
        for c in &report.coefficients {
            html.push_str("<tr><td>");
            write_html_escaped(&c.label, &mut html);
            if c.is_aliased {
                html.push_str(" (");
                write_html_escaped(l.badge_aliased, &mut html);
                html.push(')');
            }
            html.push_str("</td><td class=\"num\">");
            write_num(c.estimate, 4, &mut html);
            html.push_str("</td><td class=\"num\">");
            write_usize(c.df, &mut html);
            html.push_str("</td><td class=\"num\">");
            write_num(c.std_error, 4, &mut html);
            html.push_str("</td><td class=\"num\">");
            write_num(c.t_value, 4, &mut html);
            html.push_str("</td><td class=\"num\">");
            write_p_value_escaped(c.p_value, &mut html);
            html.push_str("</td><td class=\"num\">");
            write_num(c.ci_low, 4, &mut html);
            html.push_str("</td><td class=\"num\">");
            write_num(c.ci_high, 4, &mut html);
            html.push_str("</td><td class=\"num\">");
            write_opt_num(c.vif, 2, &mut html);
            html.push_str("</td></tr>\n");
        }
        html.push_str("</tbody></table></div>\n");

        // Equations
        html.push_str("<h3 class=\"subsection-title\">");
        write_html_escaped(l.equations_heading, &mut html);
        html.push_str("</h3>\n<div class=\"eq-box\"><div class=\"eq-label\">");
        write_html_escaped(l.coded_equation_label, &mut html);
        html.push_str("</div><div class=\"eq-formula\">");
        write_html_escaped(&report.coded_equation, &mut html);
        html.push_str("</div></div>\n");
        for eq in &report.actual_equations {
            html.push_str("<div class=\"eq-box\"><div class=\"eq-label\">");
            write_html_escaped(l.actual_equation_label, &mut html);
            if !eq.categoric_condition.trim().is_empty() {
                html.push_str(" [");
                write_html_escaped(&eq.categoric_condition, &mut html);
                html.push(']');
            }
            html.push_str("</div><div class=\"eq-formula\">");
            write_html_escaped(&eq.equation, &mut html);
            html.push_str("</div></div>\n");
        }

        // Alias relations
        if !report.alias_relations.is_empty() {
            html.push_str("<h3 class=\"subsection-title\">");
            write_html_escaped(l.aliases_heading, &mut html);
            html.push_str("</h3>\n<div class=\"eq-box\"><div class=\"eq-formula\">");
            for (i, rel) in report.alias_relations.iter().enumerate() {
                if i > 0 {
                    html.push_str("<br/>");
                }
                write_html_escaped(rel, &mut html);
            }
            html.push_str("</div></div>\n");
        }

        // Interpretation Alerts
        if !report.alerts.is_empty() {
            html.push_str("<h3 class=\"subsection-title\">");
            write_html_escaped(l.alerts_heading, &mut html);
            html.push_str("</h3>\n<div class=\"alert-list\">\n");
            for alert in &report.alerts {
                let sev_cls = match alert.severity {
                    AlertSeverity::Good => "alert-good",
                    AlertSeverity::Info => "alert-info",
                    AlertSeverity::Warning => "alert-warning",
                    AlertSeverity::Critical => "alert-critical",
                };
                html.push_str("<div class=\"alert-item ");
                html.push_str(sev_cls);
                html.push_str("\"><span class=\"alert-sev\">");
                write_html_escaped(severity_tag(alert.severity, &l), &mut html);
                html.push_str("</span>");
                write_html_escaped(alert_message(alert, lang), &mut html);
                html.push_str("</div>\n");
            }
            html.push_str("</div>\n");
        }

        html.push_str("</section>\n");
    }

    html.push_str("<footer class=\"doc-footer\">");
    write_html_escaped(l.footer_credit, &mut html);
    html.push_str("</footer>\n</main>\n</body>\n</html>\n");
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
        r#"<w:style w:type="table" w:styleId="DoeTable">"#,
        r#"<w:name w:val="DoeTable"/>"#,
        r#"<w:tblPr><w:tblStyleRowBandSize w:val="1"/></w:tblPr>"#,
        r#"<w:tcPr><w:vAlign w:val="center"/></w:tcPr>"#,
        r#"<w:tblStylePr w:type="band2Horz"><w:tcPr><w:shd w:val="clear" w:color="auto" w:fill="F8FAFC"/></w:tcPr></w:tblStylePr>"#,
        r#"</w:style>"#,
        r#"<w:style w:type="paragraph" w:styleId="c5"><w:name w:val="Cell 15"/><w:basedOn w:val="Normal"/><w:pPr><w:spacing w:before="0" w:after="0"/></w:pPr><w:rPr><w:sz w:val="15"/><w:szCs w:val="15"/></w:rPr></w:style>"#,
        r#"<w:style w:type="paragraph" w:styleId="r5"><w:name w:val="Cell 15 Right"/><w:basedOn w:val="c5"/><w:pPr><w:jc w:val="right"/></w:pPr></w:style>"#,
        r#"<w:style w:type="paragraph" w:styleId="c6"><w:name w:val="Cell 16"/><w:basedOn w:val="Normal"/><w:pPr><w:spacing w:before="0" w:after="0"/></w:pPr><w:rPr><w:sz w:val="16"/><w:szCs w:val="16"/></w:rPr></w:style>"#,
        r#"<w:style w:type="paragraph" w:styleId="r6"><w:name w:val="Cell 16 Right"/><w:basedOn w:val="c6"/><w:pPr><w:jc w:val="right"/></w:pPr></w:style>"#,
        r#"<w:style w:type="paragraph" w:styleId="c7"><w:name w:val="Cell 17"/><w:basedOn w:val="Normal"/><w:pPr><w:spacing w:before="0" w:after="0"/></w:pPr><w:rPr><w:sz w:val="17"/><w:szCs w:val="17"/></w:rPr></w:style>"#,
        r#"<w:style w:type="paragraph" w:styleId="r7"><w:name w:val="Cell 17 Right"/><w:basedOn w:val="c7"/><w:pPr><w:jc w:val="right"/></w:pPr></w:style>"#,
        r#"<w:style w:type="paragraph" w:styleId="c8"><w:name w:val="Cell 18"/><w:basedOn w:val="Normal"/><w:pPr><w:spacing w:before="0" w:after="0"/></w:pPr><w:rPr><w:sz w:val="18"/><w:szCs w:val="18"/></w:rPr></w:style>"#,
        r#"<w:style w:type="paragraph" w:styleId="r8"><w:name w:val="Cell 18 Right"/><w:basedOn w:val="c8"/><w:pPr><w:jc w:val="right"/></w:pPr></w:style>"#,
        r#"</w:styles>"#
    )
}

#[inline]
fn cell_pstyle_id(font_half_pts: u16, right_align: bool) -> Option<&'static str> {
    match (font_half_pts, right_align) {
        (15, false) => Some("c5"),
        (15, true) => Some("r5"),
        (16, false) => Some("c6"),
        (16, true) => Some("r6"),
        (17, false) => Some("c7"),
        (17, true) => Some("r7"),
        (18, false) => Some("c8"),
        (18, true) => Some("r8"),
        _ => None,
    }
}

#[inline]
fn needs_xml_space_preserve(s: &str) -> bool {
    match (s.as_bytes().first(), s.as_bytes().last()) {
        (Some(&first), Some(&last)) => {
            first.is_ascii_whitespace()
                || last.is_ascii_whitespace()
                || (first >= 0x80 && s.starts_with(char::is_whitespace))
                || (last >= 0x80 && s.ends_with(char::is_whitespace))
        }
        _ => false,
    }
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
    fn with_capacity(cap: usize) -> Self {
        let mut xml = String::with_capacity(cap);
        xml.push_str(r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>"#);
        xml.push_str(
            r#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body>"#,
        );
        Self { xml }
    }

    fn push_styled_paragraph(&mut self, style_id: &str, text: &str) {
        self.xml.push_str(r#"<w:p><w:pPr><w:pStyle w:val=""#);
        self.xml.push_str(style_id);
        self.xml.push_str(r#""/></w:pPr><w:r><w:t xml:space="preserve">"#);
        write_xml_escaped(text, &mut self.xml);
        self.xml.push_str("</w:t></w:r></w:p>");
    }

    fn push_labeled_paragraph(&mut self, label: &str, value: &str) {
        self.xml.push_str(r#"<w:p><w:r><w:rPr><w:b/><w:bCs/><w:color w:val="1E3A5F"/></w:rPr><w:t xml:space="preserve">"#);
        write_xml_escaped(label, &mut self.xml);
        self.xml.push_str(r#": </w:t></w:r><w:r><w:t xml:space="preserve">"#);
        write_xml_escaped(value, &mut self.xml);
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
        write_xml_escaped(label, &mut self.xml);
        self.xml.push_str(r#"</w:t></w:r><w:r><w:br/></w:r><w:r><w:t xml:space="preserve">"#);
        write_xml_escaped(formula, &mut self.xml);
        self.xml.push_str(r#"</w:t></w:r></w:p>"#);
    }

    fn push_alert_box(&mut self, sev: AlertSeverity, tag: &str, message: &str) {
        let (fill, border, text_color) = match sev {
            AlertSeverity::Good => ("ECFDF5", "10B981", "065F46"),
            AlertSeverity::Info => ("EFF6FF", "3B82F6", "1E40AF"),
            AlertSeverity::Warning => ("FFFBEB", "F59E0B", "92400E"),
            AlertSeverity::Critical => ("FEF2F2", "EF4444", "991B1B"),
        };
        self.xml.push_str(r#"<w:p><w:pPr><w:spacing w:before="50" w:after="70"/><w:ind w:left="120" w:right="120"/><w:shd w:val="clear" w:color="auto" w:fill=""#);
        self.xml.push_str(fill);
        self.xml.push_str(r#""/><w:pBdr><w:left w:val="single" w:sz="18" w:space="8" w:color=""#);
        self.xml.push_str(border);
        self.xml.push_str(r#""/><w:top w:val="single" w:sz="4" w:space="4" w:color=""#);
        self.xml.push_str(border);
        self.xml.push_str(r#""/><w:bottom w:val="single" w:sz="4" w:space="4" w:color=""#);
        self.xml.push_str(border);
        self.xml.push_str(r#""/><w:right w:val="single" w:sz="4" w:space="8" w:color=""#);
        self.xml.push_str(border);
        self.xml.push_str(r#""/></w:pBdr></w:pPr><w:r><w:rPr><w:b/><w:bCs/><w:color w:val=""#);
        self.xml.push_str(text_color);
        self.xml.push_str(r#""/><w:sz w:val="18"/><w:szCs w:val="18"/></w:rPr><w:t xml:space="preserve">["#);
        write_xml_escaped(tag, &mut self.xml);
        self.xml.push_str(r#"] </w:t></w:r><w:r><w:rPr><w:color w:val=""#);
        self.xml.push_str(text_color);
        self.xml.push_str(r#""/><w:sz w:val="19"/><w:szCs w:val="19"/></w:rPr><w:t xml:space="preserve">"#);
        write_xml_escaped(message, &mut self.xml);
        self.xml.push_str(r#"</w:t></w:r></w:p>"#);
    }

    fn begin_table(&mut self, headers: &[(&str, bool)], header_font_half_pts: u16) {
        let ncols = headers.len().max(1);
        // A4 printable width = 11906 - 2*1134 = 9638 twips
        let col_w = 9638usize / ncols;

        self.xml.push_str(
            r#"<w:tbl><w:tblPr><w:tblStyle w:val="DoeTable"/><w:tblW w:w="5000" w:type="pct"/><w:tblLook w:val="04A0" w:firstRow="1" w:lastRow="0" w:firstColumn="0" w:lastColumn="0" w:noHBand="0" w:noVBand="1"/><w:tblBorders><w:top w:val="single" w:sz="6" w:space="0" w:color="1E3A5F"/><w:left w:val="single" w:sz="4" w:space="0" w:color="CBD5E1"/><w:bottom w:val="single" w:sz="8" w:space="0" w:color="64748B"/><w:right w:val="single" w:sz="4" w:space="0" w:color="CBD5E1"/><w:insideH w:val="single" w:sz="4" w:space="0" w:color="E2E8F0"/><w:insideV w:val="single" w:sz="4" w:space="0" w:color="E2E8F0"/></w:tblBorders><w:tblCellMar><w:top w:w="65" w:type="dxa"/><w:left w:w="90" w:type="dxa"/><w:bottom w:w="65" w:type="dxa"/><w:right w:w="90" w:type="dxa"/></w:tblCellMar></w:tblPr><w:tblGrid>"#,
        );
        for _ in 0..ncols {
            self.xml.push_str(r#"<w:gridCol w:w=""#);
            write_usize(col_w, &mut self.xml);
            self.xml.push_str(r#""/>"#);
        }
        self.xml
            .push_str("</w:tblGrid><w:tr><w:trPr><w:tblHeader/><w:cantSplit/></w:trPr>");
        for &(text, right_align) in headers {
            self.push_cell_str(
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
    }

    #[inline]
    fn begin_row(&mut self) {
        self.xml.push_str("<w:tr><w:trPr><w:cantSplit/></w:trPr>");
    }

    #[inline]
    fn end_row(&mut self) {
        self.xml.push_str("</w:tr>");
    }

    fn end_table(&mut self) {
        self.xml.push_str(
            r#"</w:tbl><w:p><w:pPr><w:spacing w:before="0" w:after="60"/></w:pPr></w:p>"#,
        );
    }

    #[inline]
    fn begin_cell(&mut self, style: DocxCellStyle<'_>, preserve_space: bool) {
        if let Some(fill) = style.fill_hex {
            self.xml
                .push_str(r#"<w:tc><w:tcPr><w:shd w:val="clear" w:color="auto" w:fill=""#);
            self.xml.push_str(fill);
            self.xml.push_str(r#""/></w:tcPr><w:p><w:pPr>"#);
        } else {
            self.xml.push_str("<w:tc><w:p><w:pPr>");
        }
        if let Some(pstyle) = cell_pstyle_id(style.font_half_pts, style.right_align) {
            self.xml.push_str(r#"<w:pStyle w:val=""#);
            self.xml.push_str(pstyle);
            self.xml.push_str(r#""/></w:pPr><w:r>"#);
            if style.bold || style.text_color_hex.is_some() {
                self.xml.push_str("<w:rPr>");
                if style.bold {
                    self.xml.push_str("<w:b/><w:bCs/>");
                }
                if let Some(color) = style.text_color_hex {
                    self.xml.push_str(r#"<w:color w:val=""#);
                    self.xml.push_str(color);
                    self.xml.push_str(r#""/>"#);
                }
                self.xml.push_str("</w:rPr>");
            }
        } else {
            self.xml.push_str(r#"<w:spacing w:before="0" w:after="0"/>"#);
            if style.right_align {
                self.xml.push_str(r#"<w:jc w:val="right"/>"#);
            }
            self.xml.push_str("</w:pPr><w:r><w:rPr>");
            if style.bold {
                self.xml.push_str("<w:b/><w:bCs/>");
            }
            if let Some(color) = style.text_color_hex {
                self.xml.push_str(r#"<w:color w:val=""#);
                self.xml.push_str(color);
                self.xml.push_str(r#""/>"#);
            }
            self.xml.push_str(r#"<w:sz w:val=""#);
            write_usize(style.font_half_pts as usize, &mut self.xml);
            self.xml.push_str(r#""/><w:szCs w:val=""#);
            write_usize(style.font_half_pts as usize, &mut self.xml);
            self.xml.push_str(r#""/></w:rPr>"#);
        }
        if preserve_space {
            self.xml.push_str(r#"<w:t xml:space="preserve">"#);
        } else {
            self.xml.push_str("<w:t>");
        }
    }

    #[inline]
    fn end_cell(&mut self) {
        self.xml.push_str("</w:t></w:r></w:p></w:tc>");
    }

    #[inline]
    fn push_cell_str(&mut self, text: &str, style: DocxCellStyle<'_>) {
        self.begin_cell(style, needs_xml_space_preserve(text));
        write_xml_escaped(text, &mut self.xml);
        self.end_cell();
    }

    #[inline]
    fn push_cell_usize(&mut self, val: usize, style: DocxCellStyle<'_>) {
        self.begin_cell(style, false);
        write_usize(val, &mut self.xml);
        self.end_cell();
    }

    #[inline]
    fn push_cell_compact_float(&mut self, val: f64, style: DocxCellStyle<'_>) {
        self.begin_cell(style, false);
        write_compact_float(val, &mut self.xml);
        self.end_cell();
    }

    #[inline]
    fn push_cell_num(&mut self, val: f64, decimals: usize, style: DocxCellStyle<'_>) {
        self.begin_cell(style, false);
        write_num(val, decimals, &mut self.xml);
        self.end_cell();
    }

    #[inline]
    fn push_cell_opt_num(&mut self, val: Option<f64>, decimals: usize, style: DocxCellStyle<'_>) {
        self.begin_cell(style, false);
        write_opt_num(val, decimals, &mut self.xml);
        self.end_cell();
    }

    #[inline]
    fn push_cell_p_value(&mut self, val: f64, style: DocxCellStyle<'_>) {
        self.begin_cell(style, false);
        write_p_value_escaped(val, &mut self.xml);
        self.end_cell();
    }

    #[inline]
    fn push_cell_opt_p_value(&mut self, val: Option<f64>, style: DocxCellStyle<'_>) {
        self.begin_cell(style, false);
        write_opt_p_value_escaped(val, &mut self.xml);
        self.end_cell();
    }

    fn into_document_xml(mut self) -> String {
        // A4 page size (11906 x 16838 twips) with 20mm margins (1134 twips)
        self.xml.push_str(
            r#"<w:sectPr><w:pgSz w:w="11906" w:h="16838"/><w:pgMar w:top="1134" w:right="1134" w:bottom="1134" w:left="1134" w:header="708" w:footer="708" w:gutter="0"/></w:sectPr></w:body></w:document>"#,
        );
        self.xml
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

    let run_cols = 5 + table.factors.len() + table.responses.len();
    let est_cap = 16_384 + table.rows.len() * run_cols * 130 + reports.len() * 24_576;
    let mut body = DocxBodyBuilder::with_capacity(est_cap);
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
    body.begin_table(
        &[
            (l.col_symbol, false),
            (l.col_name, false),
            (l.col_units, false),
            (l.col_type, false),
            (l.col_range_levels, false),
        ],
        18,
    );
    for (idx, f) in table.factors.iter().enumerate() {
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
        body.begin_row();
        body.push_cell_str(&f.id, cell_id);
        body.push_cell_str(&f.name, cell_plain);
        body.push_cell_str(if f.units.is_empty() { "—" } else { &f.units }, cell_plain);
        match &f.kind {
            FactorType::Numeric { low, high } => {
                body.push_cell_str(l.type_numeric, cell_plain);
                body.begin_cell(cell_plain, false);
                write_compact_float(*low, &mut body.xml);
                body.xml.push_str(" .. ");
                write_compact_float(*high, &mut body.xml);
                body.end_cell();
            }
            FactorType::Categoric { levels } => {
                body.push_cell_str(l.type_categoric, cell_plain);
                let preserve = levels
                    .first()
                    .map(|s| needs_xml_space_preserve(s))
                    .unwrap_or(false)
                    || levels
                        .last()
                        .map(|s| needs_xml_space_preserve(s))
                        .unwrap_or(false);
                body.begin_cell(cell_plain, preserve);
                for (li, lv) in levels.iter().enumerate() {
                    if li > 0 {
                        body.xml.push_str(", ");
                    }
                    write_xml_escaped(lv, &mut body.xml);
                }
                body.end_cell();
            }
        }
        body.end_row();
    }
    body.end_table();

    // Responses table
    body.push_styled_paragraph("Heading2", l.responses_heading);
    body.begin_table(
        &[
            (l.col_symbol, false),
            (l.col_name, false),
            (l.col_units, false),
        ],
        18,
    );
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
        body.begin_row();
        body.push_cell_str(&r.id, cell_id);
        body.push_cell_str(&r.name, cell_plain);
        body.push_cell_str(if r.units.is_empty() { "—" } else { &r.units }, cell_plain);
        body.end_row();
    }
    body.end_table();

    // 2. Experimental Run Table (streamed directly with zero per-cell allocations)
    body.push_styled_paragraph("Heading1", l.run_table_heading);
    let mut run_header_owned: Vec<(String, bool)> = Vec::with_capacity(run_cols);
    run_header_owned.push((l.col_std.to_string(), true));
    run_header_owned.push((l.col_run.to_string(), true));
    run_header_owned.push((l.col_block.to_string(), true));
    run_header_owned.push((l.col_point_type.to_string(), false));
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
    body.begin_table(&run_headers, run_font);
    for row in &table.rows {
        let fill = if row.ignored { Some("FEF2F2") } else { None };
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

        body.begin_row();
        body.push_cell_usize(row.std_order, st_num);
        body.push_cell_usize(row.run_order, st_num);
        body.push_cell_usize(row.block, st_num);
        body.push_cell_str(row.point_type.as_str(), st_txt);
        for fi in 0..table.factors.len() {
            match row.factors.get(fi) {
                Some(FactorValue::Numeric(v)) => body.push_cell_compact_float(*v, st_num),
                Some(FactorValue::Categoric(s)) => body.push_cell_str(s, st_txt),
                None => body.push_cell_str("—", st_txt),
            }
        }
        for ri in 0..table.responses.len() {
            match row.responses.get(ri).copied().flatten() {
                Some(v) => body.push_cell_num(v, 4, st_num),
                None => body.push_cell_str("—", st_num),
            }
        }
        body.push_cell_str(
            if row.ignored {
                l.status_ignored
            } else {
                l.status_active
            },
            st_txt,
        );
        body.end_row();
    }
    body.end_table();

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
        body.begin_table(
            &[
                (l.col_source, false),
                (l.col_ss, true),
                (l.col_df, true),
                (l.col_ms, true),
                (l.col_f, true),
                (l.col_p, true),
                (l.col_sig, false),
            ],
            17,
        );
        for (i, (row, is_strong)) in collect_anova_rows(report).into_iter().enumerate() {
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
                    l.badge_aliased,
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
                    l.badge_significant,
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
                    l.badge_not_significant,
                    DocxCellStyle {
                        bold: false,
                        right_align: false,
                        fill_hex: fill,
                        text_color_hex: Some("64748B"),
                        font_half_pts: 17,
                    },
                )
            } else {
                ("", st_txt)
            };

            body.begin_row();
            body.push_cell_str(&row.source, st_txt);
            body.push_cell_num(row.ss, 4, st_num);
            body.push_cell_usize(row.df, st_num);
            body.push_cell_num(row.ms, 4, st_num);
            body.push_cell_opt_num(row.f_value, 4, st_num);
            body.push_cell_opt_p_value(row.p_value, st_num);
            body.push_cell_str(sig_text, sig_style);
            body.end_row();
        }
        body.end_table();

        // Fit Statistics (4-column paired summary table)
        body.push_styled_paragraph("Heading2", l.fit_stats_heading);
        let fs = &report.fit_stats;
        let fit_pairs: [(&str, f64, usize, &str, f64, usize); 6] = [
            ("Std. Dev.", fs.std_dev, 4, "R²", fs.r_squared, 4),
            ("Mean", fs.mean, 4, "Adjusted R²", fs.adj_r_squared, 4),
            ("C.V. %", fs.cv_percent, 2, "Predicted R²", fs.pred_r_squared, 4),
            ("PRESS", fs.press, 4, "Adeq Precision", fs.adeq_precision, 4),
            ("Log-Likelihood", fs.log_likelihood, 4, "AIC", fs.aic, 2),
            ("AICc", fs.aicc, 2, "BIC", fs.bic, 2),
        ];
        body.begin_table(
            &[
                ("Metric", false),
                ("Value", true),
                ("Metric", false),
                ("Value", true),
            ],
            18,
        );
        for (i, (k1, v1, d1, k2, v2, d2)) in fit_pairs.into_iter().enumerate() {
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
            body.begin_row();
            body.push_cell_str(k1, st_k);
            body.push_cell_num(v1, d1, st_v);
            body.push_cell_str(k2, st_k);
            body.push_cell_num(v2, d2, st_v);
            body.end_row();
        }
        body.end_table();

        // Coded Coefficients Table
        body.push_styled_paragraph("Heading2", l.coefficients_heading);
        body.begin_table(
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
            16,
        );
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
            body.begin_row();
            if c.is_aliased {
                body.begin_cell(st_txt, needs_xml_space_preserve(&c.label));
                write_xml_escaped(&c.label, &mut body.xml);
                body.xml.push_str(" (");
                write_xml_escaped(l.badge_aliased, &mut body.xml);
                body.xml.push(')');
                body.end_cell();
            } else {
                body.push_cell_str(&c.label, st_txt);
            }
            body.push_cell_num(c.estimate, 4, st_num);
            body.push_cell_usize(c.df, st_num);
            body.push_cell_num(c.std_error, 4, st_num);
            body.push_cell_num(c.t_value, 4, st_num);
            body.push_cell_p_value(c.p_value, st_num);
            body.push_cell_num(c.ci_low, 4, st_num);
            body.push_cell_num(c.ci_high, 4, st_num);
            body.push_cell_opt_num(c.vif, 2, st_num);
            body.end_row();
        }
        body.end_table();

        // Final Equations
        body.push_styled_paragraph("Heading2", l.equations_heading);
        body.push_equation_box(l.coded_equation_label, &report.coded_equation);
        for eq in &report.actual_equations {
            if eq.categoric_condition.trim().is_empty() {
                body.push_equation_box(l.actual_equation_label, &eq.equation);
            } else {
                let eq_lbl = format!("{} [{}]", l.actual_equation_label, eq.categoric_condition);
                body.push_equation_box(&eq_lbl, &eq.equation);
            }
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
    use crate::io::xlsx::escape_xml;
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

    #[test]
    fn fixed_decimal_fast_path_matches_std_fmt_exact() {
        let vals = [
            0.0,
            -0.0,
            1.0,
            -1.0,
            0.00004,
            -0.00004,
            0.00005,
            0.00015,
            1.00005,
            1.00015,
            1.00025,
            99.99999,
            -99.99999,
            123456.789012,
            -0.8118365279035231,
            82.68460016338084,
            1e11,
            1e12,
            -1e12,
        ];
        for &v in &vals {
            let clean = if v == 0.0 { 0.0 } else { v };
            for decimals in [2usize, 4usize] {
                let mut fast = String::new();
                write_fixed_decimals(clean, decimals, false, &mut fast);
                let expected = format!("{:.*}", decimals, clean);
                // Note: -0.00004 formats as "-0.0000" in std::fmt while write_fixed_decimals
                // prints "0.0000" when rounded == 0 (avoiding negative zero display).
                let expected_clean = if expected == "-0.00" || expected == "-0.0000" {
                    expected[1..].to_string()
                } else {
                    expected
                };
                assert_eq!(
                    fast, expected_clean,
                    "Mismatch for v={v} decimals={decimals}"
                );

                let mut fast_trim = String::new();
                write_fixed_decimals(clean, decimals, true, &mut fast_trim);
                let exp_trim = expected_clean
                    .trim_end_matches('0')
                    .trim_end_matches('.')
                    .to_string();
                assert_eq!(
                    fast_trim, exp_trim,
                    "Trimmed mismatch for v={v} decimals={decimals}"
                );
            }
        }
    }
}

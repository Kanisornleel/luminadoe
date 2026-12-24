//! Pure-Rust, zero-dependency Excel (`.xlsx` OOXML) workbook exporter & importer.
//!
//! - Export produces multi-sheet OOXML workbooks (`Design` sheet + one formatted sheet per
//!   [`AnovaReport`]) compatible with Microsoft Excel, LibreOffice Calc, and Google Sheets.
//! - Import reads both STORE and DEFLATE-compressed `.xlsx` files via [`crate::io::zip::ZipReader`]
//!   and parses XML parts via [`crate::io::dxpx::parse_xml`].

use crate::anova::{AlertSeverity, AnovaReport, AnovaRow};
use crate::error::{DoeError, DoeResult};
use crate::io::csv::design_table_from_delimited_with_sep;
use crate::io::dxpx::{parse_xml, XmlElement};
use crate::io::zip::{ZipReader, ZipWriter};
use crate::transform::transform_lhs_label;
use crate::types::{DesignTable, FactorValue, PointType, SumOfSquaresType};

/// Preview of the first worksheet extracted from an `.xlsx` workbook.
#[derive(Debug, Clone, PartialEq)]
pub struct XlsxSheetPreview {
    pub sheet_name: String,
    pub headers: Vec<String>,
    pub rows: Vec<Vec<String>>,
}

// Style indices matching `build_styles_xml()`
const STYLE_NORMAL: u32 = 0;
const STYLE_HEADER: u32 = 1;
const STYLE_TITLE: u32 = 2;
const STYLE_NUM_4DEC: u32 = 3;
const STYLE_BOLD: u32 = 4;
const STYLE_SIGNIFICANT: u32 = 5;
const STYLE_SECTION: u32 = 6;

// ============================================================================
// XML & Excel Cell Reference Utilities
// ============================================================================

/// Escape text for XML text nodes and attributes, stripping illegal XML 1.0 control characters.
pub(crate) fn escape_xml(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for ch in input.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            '\t' | '\n' | '\r' => out.push(ch),
            c if (c as u32) < 0x20 || c == '\u{FFFE}' || c == '\u{FFFF}' => {}
            c => out.push(c),
        }
    }
    out
}

/// Convert a 0-based column index to Excel column letters (`0 -> "A"`, `25 -> "Z"`, `26 -> "AA"`).
pub(crate) fn col_index_to_letters(col: usize) -> String {
    let mut n = col + 1;
    let mut chars = Vec::new();
    while n > 0 {
        n -= 1;
        chars.push((b'A' + (n % 26) as u8) as char);
        n /= 26;
    }
    chars.into_iter().rev().collect()
}

/// Parse the 0-based column index from an Excel A1 cell reference (`"A1" -> 0`, `"AA12" -> 26`).
pub(crate) fn parse_cell_col_index(cell_ref: &str) -> Option<usize> {
    let mut col: usize = 0;
    let mut seen_letter = false;
    for b in cell_ref.bytes() {
        if b.is_ascii_alphabetic() {
            seen_letter = true;
            let upper = b.to_ascii_uppercase();
            col = col
                .checked_mul(26)?
                .checked_add((upper - b'A' + 1) as usize)?;
        } else {
            break;
        }
    }
    if seen_letter && col > 0 {
        Some(col - 1)
    } else {
        None
    }
}

/// Sanitize an Excel sheet name (max 31 Unicode scalar values, forbidden characters removed,
/// unique case-insensitively across `existing`).
fn sanitize_sheet_name(raw: &str, existing: &[String]) -> String {
    let mut cleaned: String = raw
        .chars()
        .map(|c| match c {
            '\\' | '/' | '?' | '*' | '[' | ']' | ':' => '_',
            c if (c as u32) < 0x20 => ' ',
            c => c,
        })
        .collect();
    cleaned = cleaned.trim().trim_matches('\'').to_string();
    if cleaned.is_empty() {
        cleaned = "Sheet".to_string();
    }

    let base: String = cleaned.chars().take(31).collect();
    let base = base.trim_end_matches('\'').to_string();
    let base = if base.is_empty() {
        "Sheet".to_string()
    } else {
        base
    };

    if !existing.iter().any(|s| s.eq_ignore_ascii_case(&base)) {
        return base;
    }

    for suffix_num in 2usize..=999 {
        let suffix = format!(" ({})", suffix_num);
        let max_prefix = 31usize.saturating_sub(suffix.chars().count());
        let prefix: String = base.chars().take(max_prefix).collect();
        let candidate = format!("{}{}", prefix.trim_end_matches('\''), suffix);
        if !existing.iter().any(|s| s.eq_ignore_ascii_case(&candidate)) {
            return candidate;
        }
    }
    format!("Sheet{}", existing.len() + 1)
}

// ============================================================================
// Lightweight Worksheet XML Builder
// ============================================================================

enum XlsxCell {
    Text { text: String, style: u32 },
    Number { val: f64, style: u32 },
    Empty,
}

impl XlsxCell {
    fn text(s: impl Into<String>, style: u32) -> Self {
        Self::Text {
            text: s.into(),
            style,
        }
    }

    fn num(val: f64, style: u32) -> Self {
        if val.is_finite() {
            Self::Number { val, style }
        } else if val.is_infinite() {
            Self::Text {
                text: if val.is_sign_positive() {
                    "Inf".to_string()
                } else {
                    "-Inf".to_string()
                },
                style: STYLE_NORMAL,
            }
        } else {
            Self::Empty
        }
    }

    fn opt_num(val: Option<f64>, style: u32) -> Self {
        match val {
            Some(v) => Self::num(v, style),
            None => Self::Empty,
        }
    }

    fn display_width(&self) -> usize {
        match self {
            XlsxCell::Text { text, .. } => text.chars().count().min(60),
            XlsxCell::Number { .. } => 12,
            XlsxCell::Empty => 0,
        }
    }
}

struct SheetBuilder {
    rows: Vec<Vec<XlsxCell>>,
}

impl SheetBuilder {
    fn new() -> Self {
        Self { rows: Vec::new() }
    }

    fn push_row(&mut self, cells: Vec<XlsxCell>) {
        self.rows.push(cells);
    }

    fn push_blank_row(&mut self) {
        self.rows.push(Vec::new());
    }

    fn into_xml(self) -> String {
        let max_cols = self.rows.iter().map(|r| r.len()).max().unwrap_or(1);
        let mut col_widths = vec![10usize; max_cols];
        for row in &self.rows {
            for (c_idx, cell) in row.iter().enumerate() {
                let w = cell.display_width() + 3;
                if w > col_widths[c_idx] {
                    col_widths[c_idx] = w.min(48);
                }
            }
        }

        let mut xml = String::with_capacity(4096);
        xml.push_str(r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>"#);
        xml.push_str(
            r#"<worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main">"#,
        );

        // Column widths
        xml.push_str("<cols>");
        for (i, &w) in col_widths.iter().enumerate() {
            let col_1 = i + 1;
            xml.push_str(&format!(
                r#"<col min="{}" max="{}" width="{}" customWidth="1"/>"#,
                col_1, col_1, w
            ));
        }
        xml.push_str("</cols>");

        xml.push_str("<sheetData>");
        for (r_idx, row) in self.rows.into_iter().enumerate() {
            let r_num = r_idx + 1;
            if row.is_empty() {
                continue;
            }
            xml.push_str(&format!(r#"<row r="{}">"#, r_num));
            for (c_idx, cell) in row.into_iter().enumerate() {
                let cell_ref = format!("{}{}", col_index_to_letters(c_idx), r_num);
                match cell {
                    XlsxCell::Empty => {}
                    XlsxCell::Number { val, style } => {
                        let clean_val = if val == 0.0 { 0.0 } else { val };
                        if style == 0 {
                            xml.push_str(&format!(r#"<c r="{}"><v>{}</v></c>"#, cell_ref, clean_val));
                        } else {
                            xml.push_str(&format!(
                                r#"<c r="{}" s="{}"><v>{}</v></c>"#,
                                cell_ref, style, clean_val
                            ));
                        }
                    }
                    XlsxCell::Text { text, style } => {
                        let escaped = escape_xml(&text);
                        let preserve = text.starts_with(' ')
                            || text.ends_with(' ')
                            || text.contains('\n')
                            || text.contains('\t');
                        let space_attr = if preserve {
                            r#" xml:space="preserve""#
                        } else {
                            ""
                        };
                        if style == 0 {
                            xml.push_str(&format!(
                                r#"<c r="{}" t="inlineStr"><is><t{}>{}</t></is></c>"#,
                                cell_ref, space_attr, escaped
                            ));
                        } else {
                            xml.push_str(&format!(
                                r#"<c r="{}" t="inlineStr" s="{}"><is><t{}>{}</t></is></c>"#,
                                cell_ref, style, space_attr, escaped
                            ));
                        }
                    }
                }
            }
            xml.push_str("</row>");
        }
        xml.push_str("</sheetData>");
        xml.push_str("</worksheet>");
        xml
    }
}

// ============================================================================
// OOXML Package Builders (.xlsx Export)
// ============================================================================

fn build_content_types_xml(sheet_count: usize) -> String {
    let mut xml = String::new();
    xml.push_str(r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>"#);
    xml.push_str(r#"<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">"#);
    xml.push_str(r#"<Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>"#);
    xml.push_str(r#"<Default Extension="xml" ContentType="application/xml"/>"#);
    xml.push_str(r#"<Override PartName="/xl/workbook.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml"/>"#);
    xml.push_str(r#"<Override PartName="/xl/styles.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.styles+xml"/>"#);
    for idx in 1..=sheet_count {
        xml.push_str(&format!(
            r#"<Override PartName="/xl/worksheets/sheet{}.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml"/>"#,
            idx
        ));
    }
    xml.push_str("</Types>");
    xml
}

fn build_root_rels_xml() -> &'static str {
    concat!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>"#,
        r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">"#,
        r#"<Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="xl/workbook.xml"/>"#,
        r#"</Relationships>"#
    )
}

fn build_workbook_xml(sheet_names: &[String]) -> String {
    let mut xml = String::new();
    xml.push_str(r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>"#);
    xml.push_str(
        r#"<workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships">"#,
    );
    xml.push_str("<sheets>");
    for (i, name) in sheet_names.iter().enumerate() {
        let sheet_id = i + 1;
        xml.push_str(&format!(
            r#"<sheet name="{}" sheetId="{}" r:id="rId{}"/>"#,
            escape_xml(name),
            sheet_id,
            sheet_id
        ));
    }
    xml.push_str("</sheets>");
    xml.push_str("</workbook>");
    xml
}

fn build_workbook_rels_xml(sheet_count: usize) -> String {
    let mut xml = String::new();
    xml.push_str(r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>"#);
    xml.push_str(
        r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">"#,
    );
    for idx in 1..=sheet_count {
        xml.push_str(&format!(
            r#"<Relationship Id="rId{}" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet{}.xml"/>"#,
            idx, idx
        ));
    }
    xml.push_str(&format!(
        r#"<Relationship Id="rId{}" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/styles" Target="styles.xml"/>"#,
        sheet_count + 1
    ));
    xml.push_str("</Relationships>");
    xml
}

fn build_styles_xml() -> &'static str {
    // Note: Excel requires fillId 0 = "none" and fillId 1 = "gray125" before custom solid fills.
    concat!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>"#,
        r#"<styleSheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main">"#,
        r#"<numFmts count="1">"#,
        r#"<numFmt numFmtId="164" formatCode="0.0000"/>"#,
        r#"</numFmts>"#,
        r#"<fonts count="5">"#,
        r#"<font><sz val="11"/><color rgb="FF0F172A"/><name val="Calibri"/></font>"#,
        r#"<font><b/><sz val="11"/><color rgb="FF0F172A"/><name val="Calibri"/></font>"#,
        r#"<font><b/><sz val="13"/><color rgb="FF1E3A5F"/><name val="Calibri"/></font>"#,
        r#"<font><b/><sz val="11"/><color rgb="FF047857"/><name val="Calibri"/></font>"#,
        r#"<font><b/><sz val="11"/><color rgb="FF1E3A5F"/><name val="Calibri"/></font>"#,
        r#"</fonts>"#,
        r#"<fills count="4">"#,
        r#"<fill><patternFill patternType="none"/></fill>"#,
        r#"<fill><patternFill patternType="gray125"/></fill>"#,
        r#"<fill><patternFill patternType="solid"><fgColor rgb="FFE8EDF5"/><bgColor indexed="64"/></patternFill></fill>"#,
        r#"<fill><patternFill patternType="solid"><fgColor rgb="FFECFDF5"/><bgColor indexed="64"/></patternFill></fill>"#,
        r#"</fills>"#,
        r#"<borders count="2">"#,
        r#"<border><left/><right/><top/><bottom/><diagonal/></border>"#,
        r#"<border><left/><right/><top/><bottom style="thin"><color rgb="FF94A3B8"/></bottom><diagonal/></border>"#,
        r#"</borders>"#,
        r#"<cellStyleXfs count="1"><xf numFmtId="0" fontId="0" fillId="0" borderId="0"/></cellStyleXfs>"#,
        r#"<cellXfs count="7">"#,
        // 0: STYLE_NORMAL
        r#"<xf numFmtId="0" fontId="0" fillId="0" borderId="0" xfId="0"/>"#,
        // 1: STYLE_HEADER
        r#"<xf numFmtId="0" fontId="1" fillId="2" borderId="1" xfId="0" applyFont="1" applyFill="1" applyBorder="1"/>"#,
        // 2: STYLE_TITLE
        r#"<xf numFmtId="0" fontId="2" fillId="0" borderId="0" xfId="0" applyFont="1"/>"#,
        // 3: STYLE_NUM_4DEC
        r#"<xf numFmtId="164" fontId="0" fillId="0" borderId="0" xfId="0" applyNumberFormat="1"/>"#,
        // 4: STYLE_BOLD
        r#"<xf numFmtId="0" fontId="1" fillId="0" borderId="0" xfId="0" applyFont="1"/>"#,
        // 5: STYLE_SIGNIFICANT
        r#"<xf numFmtId="0" fontId="3" fillId="3" borderId="0" xfId="0" applyFont="1" applyFill="1"/>"#,
        // 6: STYLE_SECTION
        r#"<xf numFmtId="0" fontId="4" fillId="0" borderId="1" xfId="0" applyFont="1" applyBorder="1"/>"#,
        r#"</cellXfs>"#,
        r#"</styleSheet>"#
    )
}

fn build_design_sheet_xml(table: &DesignTable) -> String {
    let mut sb = SheetBuilder::new();

    // Header row matching LuminaDOE CSV export convention for seamless re-import round-trip.
    let mut header = Vec::with_capacity(6 + table.factors.len() + table.responses.len());
    header.push(XlsxCell::text("Std", STYLE_HEADER));
    header.push(XlsxCell::text("Run", STYLE_HEADER));
    header.push(XlsxCell::text("Block", STYLE_HEADER));
    header.push(XlsxCell::text("PointType", STYLE_HEADER));
    for f in &table.factors {
        let label = if f.name.trim().is_empty() {
            &f.id
        } else {
            &f.name
        };
        header.push(XlsxCell::text(label, STYLE_HEADER));
    }
    for r in &table.responses {
        let label = if r.name.trim().is_empty() {
            &r.id
        } else {
            &r.name
        };
        header.push(XlsxCell::text(label, STYLE_HEADER));
    }
    header.push(XlsxCell::text("Ignored", STYLE_HEADER));
    header.push(XlsxCell::text("Note", STYLE_HEADER));
    sb.push_row(header);

    for row in &table.rows {
        let mut cells = Vec::with_capacity(6 + table.factors.len() + table.responses.len());
        cells.push(XlsxCell::num(row.std_order as f64, STYLE_NORMAL));
        cells.push(XlsxCell::num(row.run_order as f64, STYLE_NORMAL));
        cells.push(XlsxCell::num(row.block as f64, STYLE_NORMAL));
        cells.push(XlsxCell::text(row.point_type.as_str(), STYLE_NORMAL));

        for fi in 0..table.factors.len() {
            match row.factors.get(fi) {
                Some(FactorValue::Numeric(v)) => cells.push(XlsxCell::num(*v, STYLE_NORMAL)),
                Some(FactorValue::Categoric(s)) => cells.push(XlsxCell::text(s, STYLE_NORMAL)),
                None => cells.push(XlsxCell::Empty),
            }
        }
        for ri in 0..table.responses.len() {
            match row.responses.get(ri).copied().flatten() {
                Some(v) => cells.push(XlsxCell::num(v, STYLE_NORMAL)),
                None => cells.push(XlsxCell::Empty),
            }
        }

        cells.push(XlsxCell::text(
            if row.ignored { "true" } else { "false" },
            STYLE_NORMAL,
        ));
        cells.push(XlsxCell::text(&row.note, STYLE_NORMAL));
        sb.push_row(cells);
    }

    sb.into_xml()
}

fn ss_type_label(ss: SumOfSquaresType) -> &'static str {
    match ss {
        SumOfSquaresType::TypeI => "Type I (Sequential)",
        SumOfSquaresType::TypeII => "Type II (Hierarchical)",
        SumOfSquaresType::TypeIII => "Type III (Partial)",
    }
}

fn severity_label(sev: AlertSeverity) -> &'static str {
    match sev {
        AlertSeverity::Info => "INFO",
        AlertSeverity::Good => "GOOD",
        AlertSeverity::Warning => "WARNING",
        AlertSeverity::Critical => "CRITICAL",
    }
}

fn push_anova_row(sb: &mut SheetBuilder, row: &AnovaRow, bold_source: bool) {
    let src_style = if bold_source {
        STYLE_BOLD
    } else {
        STYLE_NORMAL
    };
    let sig_cell = if row.is_aliased {
        XlsxCell::text("aliased", STYLE_NORMAL)
    } else if row.significant {
        XlsxCell::text("significant", STYLE_SIGNIFICANT)
    } else if row.p_value.is_some() {
        XlsxCell::text("not significant", STYLE_NORMAL)
    } else {
        XlsxCell::Empty
    };

    sb.push_row(vec![
        XlsxCell::text(&row.source, src_style),
        XlsxCell::num(row.ss, STYLE_NUM_4DEC),
        XlsxCell::num(row.df as f64, STYLE_NORMAL),
        XlsxCell::num(row.ms, STYLE_NUM_4DEC),
        XlsxCell::opt_num(row.f_value, STYLE_NUM_4DEC),
        XlsxCell::opt_num(row.p_value, STYLE_NUM_4DEC),
        sig_cell,
    ]);
}

fn build_anova_sheet_xml(table: &DesignTable, report: &AnovaReport) -> String {
    let mut sb = SheetBuilder::new();

    let title = if report.response_units.trim().is_empty() {
        format!("ANOVA Report — {}", report.response_name)
    } else {
        format!(
            "ANOVA Report — {} ({})",
            report.response_name, report.response_units
        )
    };
    sb.push_row(vec![XlsxCell::text(title, STYLE_TITLE)]);
    sb.push_row(vec![
        XlsxCell::text("Design", STYLE_BOLD),
        XlsxCell::text(&table.name, STYLE_NORMAL),
        XlsxCell::text("Transform", STYLE_BOLD),
        XlsxCell::text(
            transform_lhs_label(&report.response_name, report.transform),
            STYLE_NORMAL,
        ),
        XlsxCell::text("Sum of Squares", STYLE_BOLD),
        XlsxCell::text(ss_type_label(report.ss_type), STYLE_NORMAL),
    ]);
    sb.push_row(vec![
        XlsxCell::text("Observations (N)", STYLE_BOLD),
        XlsxCell::num(report.n_obs as f64, STYLE_NORMAL),
        XlsxCell::text("Significance Level (alpha)", STYLE_BOLD),
        XlsxCell::num(report.alpha, STYLE_NUM_4DEC),
    ]);
    sb.push_blank_row();

    // 1. ANOVA Table
    sb.push_row(vec![XlsxCell::text("ANOVA Table", STYLE_SECTION)]);
    sb.push_row(vec![
        XlsxCell::text("Source", STYLE_HEADER),
        XlsxCell::text("Sum of Squares", STYLE_HEADER),
        XlsxCell::text("df", STYLE_HEADER),
        XlsxCell::text("Mean Square", STYLE_HEADER),
        XlsxCell::text("F-value", STYLE_HEADER),
        XlsxCell::text("p-value", STYLE_HEADER),
        XlsxCell::text("Significance", STYLE_HEADER),
    ]);
    if let Some(ref blk) = report.block_row {
        push_anova_row(&mut sb, blk, false);
    }
    push_anova_row(&mut sb, &report.model_row, true);
    for tr in &report.term_rows {
        push_anova_row(&mut sb, tr, false);
    }
    if let Some(ref curv) = report.curvature_row {
        push_anova_row(&mut sb, curv, false);
    }
    push_anova_row(&mut sb, &report.residual_row, false);
    if let Some(ref lof) = report.lack_of_fit_row {
        push_anova_row(&mut sb, lof, false);
    }
    if let Some(ref pe) = report.pure_error_row {
        push_anova_row(&mut sb, pe, false);
    }
    push_anova_row(&mut sb, &report.total_row, true);
    sb.push_blank_row();

    // 2. Fit Statistics
    let fs = &report.fit_stats;
    sb.push_row(vec![XlsxCell::text("Fit Statistics", STYLE_SECTION)]);
    sb.push_row(vec![
        XlsxCell::text("Statistic", STYLE_HEADER),
        XlsxCell::text("Value", STYLE_HEADER),
        XlsxCell::text("Statistic", STYLE_HEADER),
        XlsxCell::text("Value", STYLE_HEADER),
    ]);
    let fit_pairs: [(&str, f64, &str, f64); 6] = [
        ("Std. Dev.", fs.std_dev, "R²", fs.r_squared),
        ("Mean", fs.mean, "Adjusted R²", fs.adj_r_squared),
        ("C.V. %", fs.cv_percent, "Predicted R²", fs.pred_r_squared),
        ("PRESS", fs.press, "Adeq Precision", fs.adeq_precision),
        ("Log-Likelihood", fs.log_likelihood, "AIC", fs.aic),
        ("AICc", fs.aicc, "BIC", fs.bic),
    ];
    for (k1, v1, k2, v2) in fit_pairs {
        sb.push_row(vec![
            XlsxCell::text(k1, STYLE_BOLD),
            XlsxCell::num(v1, STYLE_NUM_4DEC),
            XlsxCell::text(k2, STYLE_BOLD),
            XlsxCell::num(v2, STYLE_NUM_4DEC),
        ]);
    }
    sb.push_blank_row();

    // 3. Coefficients in Terms of Coded Factors
    sb.push_row(vec![XlsxCell::text(
        "Coefficients in Terms of Coded Factors",
        STYLE_SECTION,
    )]);
    sb.push_row(vec![
        XlsxCell::text("Factor", STYLE_HEADER),
        XlsxCell::text("Coefficient Estimate", STYLE_HEADER),
        XlsxCell::text("df", STYLE_HEADER),
        XlsxCell::text("Standard Error", STYLE_HEADER),
        XlsxCell::text("t-value", STYLE_HEADER),
        XlsxCell::text("p-value", STYLE_HEADER),
        XlsxCell::text("95% CI Low", STYLE_HEADER),
        XlsxCell::text("95% CI High", STYLE_HEADER),
        XlsxCell::text("VIF", STYLE_HEADER),
        XlsxCell::text("Status", STYLE_HEADER),
    ]);
    for c in &report.coefficients {
        sb.push_row(vec![
            XlsxCell::text(&c.label, STYLE_NORMAL),
            XlsxCell::num(c.estimate, STYLE_NUM_4DEC),
            XlsxCell::num(c.df as f64, STYLE_NORMAL),
            XlsxCell::num(c.std_error, STYLE_NUM_4DEC),
            XlsxCell::num(c.t_value, STYLE_NUM_4DEC),
            XlsxCell::num(c.p_value, STYLE_NUM_4DEC),
            XlsxCell::num(c.ci_low, STYLE_NUM_4DEC),
            XlsxCell::num(c.ci_high, STYLE_NUM_4DEC),
            XlsxCell::opt_num(c.vif, STYLE_NUM_4DEC),
            XlsxCell::text(if c.is_aliased { "Aliased" } else { "Estimated" }, STYLE_NORMAL),
        ]);
    }
    sb.push_blank_row();

    // 4. Final Equations
    sb.push_row(vec![XlsxCell::text("Final Equations", STYLE_SECTION)]);
    sb.push_row(vec![
        XlsxCell::text("Coded Factors", STYLE_BOLD),
        XlsxCell::text(&report.coded_equation, STYLE_NORMAL),
    ]);
    for eq in &report.actual_equations {
        let label = if eq.categoric_condition.trim().is_empty() {
            "Actual Factors".to_string()
        } else {
            format!("Actual ({})", eq.categoric_condition)
        };
        sb.push_row(vec![
            XlsxCell::text(label, STYLE_BOLD),
            XlsxCell::text(&eq.equation, STYLE_NORMAL),
        ]);
    }

    // 5. Aliased Terms / Alias Relations (if any)
    if !report.alias_relations.is_empty() {
        sb.push_blank_row();
        sb.push_row(vec![XlsxCell::text("Alias Relations", STYLE_SECTION)]);
        for rel in &report.alias_relations {
            sb.push_row(vec![XlsxCell::text(rel, STYLE_NORMAL)]);
        }
    }

    // 6. Smart Interpretation Alerts (if any)
    if !report.alerts.is_empty() {
        sb.push_blank_row();
        sb.push_row(vec![XlsxCell::text(
            "Statistical Interpretation Alerts",
            STYLE_SECTION,
        )]);
        sb.push_row(vec![
            XlsxCell::text("Severity", STYLE_HEADER),
            XlsxCell::text("Code", STYLE_HEADER),
            XlsxCell::text("Interpretation (EN)", STYLE_HEADER),
            XlsxCell::text("Interpretation (TH)", STYLE_HEADER),
        ]);
        for alert in &report.alerts {
            sb.push_row(vec![
                XlsxCell::text(severity_label(alert.severity), STYLE_BOLD),
                XlsxCell::text(&alert.code, STYLE_NORMAL),
                XlsxCell::text(&alert.message_en, STYLE_NORMAL),
                XlsxCell::text(&alert.message_th, STYLE_NORMAL),
            ]);
        }
    }

    sb.into_xml()
}

/// Export a [`DesignTable`] and zero or more [`AnovaReport`]s to a valid multi-sheet `.xlsx`
/// OOXML workbook byte vector.
pub fn export_design_to_xlsx(
    table: &DesignTable,
    reports: &[AnovaReport],
) -> DoeResult<Vec<u8>> {
    let mut sheet_names: Vec<String> = Vec::with_capacity(1 + reports.len());
    let mut sheet_xmls: Vec<String> = Vec::with_capacity(1 + reports.len());

    sheet_names.push(sanitize_sheet_name("Design", &sheet_names));
    sheet_xmls.push(build_design_sheet_xml(table));

    for (idx, report) in reports.iter().enumerate() {
        let raw_name = if report.response_name.trim().is_empty() {
            format!("ANOVA R{}", idx + 1)
        } else {
            format!("ANOVA - {}", report.response_name.trim())
        };
        let unique = sanitize_sheet_name(&raw_name, &sheet_names);
        sheet_names.push(unique);
        sheet_xmls.push(build_anova_sheet_xml(table, report));
    }

    let mut zw = ZipWriter::new();
    zw.add_text_file("[Content_Types].xml", &build_content_types_xml(sheet_xmls.len()));
    zw.add_text_file("_rels/.rels", build_root_rels_xml());
    zw.add_text_file("xl/workbook.xml", &build_workbook_xml(&sheet_names));
    zw.add_text_file(
        "xl/_rels/workbook.xml.rels",
        &build_workbook_rels_xml(sheet_xmls.len()),
    );
    zw.add_text_file("xl/styles.xml", build_styles_xml());

    for (i, xml) in sheet_xmls.iter().enumerate() {
        zw.add_text_file(&format!("xl/worksheets/sheet{}.xml", i + 1), xml);
    }

    Ok(zw.finish())
}

// ============================================================================
// OOXML Reader (.xlsx Inspection & Import)
// ============================================================================

/// Extract text from a SpreadsheetML `<si>` (shared string item) or `<is>` (inline string).
/// Handles both plain `<t>` and rich-text `<r><t>` runs while ignoring `<rPh>` phonetic runs.
fn extract_spreadsheet_rich_text(el: &XmlElement) -> String {
    let mut out = String::new();
    for child in &el.children {
        if child.tag_eq_ci("t") {
            out.push_str(&child.text);
        } else if child.tag_eq_ci("r") {
            for r_child in &child.children {
                if r_child.tag_eq_ci("t") {
                    out.push_str(&r_child.text);
                }
            }
        }
    }
    if out.is_empty() && !el.text.is_empty() {
        el.text.clone()
    } else {
        out
    }
}

fn load_shared_strings(zr: &ZipReader<'_>) -> DoeResult<Vec<String>> {
    if !zr.contains("xl/sharedStrings.xml") {
        return Ok(Vec::new());
    }
    let xml = zr.read_file_string("xl/sharedStrings.xml")?;
    let root = parse_xml(&xml)?;
    let mut strings = Vec::new();
    for child in &root.children {
        if child.tag_eq_ci("si") {
            strings.push(extract_spreadsheet_rich_text(child));
        }
    }
    Ok(strings)
}

/// Resolve the first worksheet path and name from `xl/workbook.xml` + `xl/_rels/workbook.xml.rels`,
/// falling back cleanly to `xl/worksheets/sheet1.xml` when metadata is minimal.
fn resolve_first_sheet(zr: &ZipReader<'_>) -> (String, String) {
    let fallback = ("Sheet1".to_string(), "xl/worksheets/sheet1.xml".to_string());

    let wb_xml = match zr.read_file_string("xl/workbook.xml") {
        Ok(s) => s,
        Err(_) => return fallback,
    };
    let wb_root = match parse_xml(&wb_xml) {
        Ok(r) => r,
        Err(_) => return fallback,
    };
    let Some(sheets_el) = wb_root.child_ci("sheets") else {
        return fallback;
    };
    let Some(first_sheet) = sheets_el.child_ci("sheet") else {
        return fallback;
    };

    let sheet_name = first_sheet
        .attr_ci("name")
        .filter(|s| !s.trim().is_empty())
        .unwrap_or("Sheet1")
        .to_string();

    let Some(rel_id) = first_sheet.attr_ci("id") else {
        return (sheet_name, fallback.1);
    };

    let rels_xml = match zr.read_file_string("xl/_rels/workbook.xml.rels") {
        Ok(s) => s,
        Err(_) => return (sheet_name, fallback.1),
    };
    let rels_root = match parse_xml(&rels_xml) {
        Ok(r) => r,
        Err(_) => return (sheet_name, fallback.1),
    };

    for rel in &rels_root.children {
        if rel.tag_eq_ci("Relationship") && rel.attr_ci("Id") == Some(rel_id) {
            if let Some(target) = rel.attr_ci("Target") {
                let target_clean = target.replace('\\', "/");
                let resolved = if let Some(stripped) = target_clean.strip_prefix('/') {
                    stripped.to_string()
                } else if target_clean.starts_with("xl/") {
                    target_clean
                } else {
                    format!("xl/{}", target_clean.trim_start_matches("./"))
                };
                if zr.contains(&resolved) {
                    return (sheet_name, resolved);
                }
            }
        }
    }

    (sheet_name, fallback.1)
}

/// Inspect the first worksheet of an `.xlsx` file, returning its column headers and data rows.
///
/// Supports both STORE and DEFLATE-compressed Excel workbooks, shared strings (`xl/sharedStrings.xml`),
/// inline strings (`t="inlineStr"`), formula strings (`t="str"`), booleans (`t="b"`), and numeric cells.
pub fn inspect_xlsx(bytes: &[u8]) -> DoeResult<XlsxSheetPreview> {
    let zr = ZipReader::from_bytes(bytes)?;
    let shared_strings = load_shared_strings(&zr)?;
    let (sheet_name, sheet_path) = resolve_first_sheet(&zr);

    let sheet_xml = zr.read_file_string(&sheet_path)?;
    let sheet_root = parse_xml(&sheet_xml)?;
    let sheet_data = sheet_root.child_ci("sheetData").ok_or_else(|| {
        DoeError::ParseError(format!(
            "Worksheet '{}' is missing <sheetData>",
            sheet_path
        ))
    })?;

    let mut raw_rows: Vec<Vec<String>> = Vec::new();
    let mut max_cols: usize = 0;

    for row_el in sheet_data.children_ci("row") {
        let mut row_cells: Vec<String> = Vec::new();
        let mut next_col: usize = 0;

        for cell_el in row_el.children_ci("c") {
            let col_idx = cell_el
                .attr("r")
                .and_then(parse_cell_col_index)
                .unwrap_or(next_col);
            next_col = col_idx + 1;

            let cell_type = cell_el.attr("t").unwrap_or("n");
            let value = match cell_type {
                "s" => {
                    if let Some(v_el) = cell_el.child_ci("v") {
                        let idx_str = v_el.text_trimmed();
                        let idx = idx_str.parse::<usize>().map_err(|_| {
                            DoeError::ParseError(format!(
                                "Invalid shared string index '{}' in worksheet",
                                idx_str
                            ))
                        })?;
                        shared_strings.get(idx).cloned().ok_or_else(|| {
                            DoeError::ParseError(format!(
                                "Shared string index {} out of bounds (table size {})",
                                idx,
                                shared_strings.len()
                            ))
                        })?
                    } else {
                        String::new()
                    }
                }
                "inlineStr" => {
                    if let Some(is_el) = cell_el.child_ci("is") {
                        extract_spreadsheet_rich_text(is_el)
                    } else {
                        String::new()
                    }
                }
                "str" | "e" => cell_el
                    .child_ci("v")
                    .map(|v| v.text.clone())
                    .unwrap_or_default(),
                "b" => match cell_el.child_ci("v").map(|v| v.text_trimmed()) {
                    Some("1") => "true".to_string(),
                    Some("0") => "false".to_string(),
                    Some(other) => other.to_string(),
                    None => String::new(),
                },
                _ => cell_el
                    .child_ci("v")
                    .map(|v| v.text_trimmed().to_string())
                    .unwrap_or_default(),
            };

            if col_idx >= row_cells.len() {
                row_cells.resize(col_idx + 1, String::new());
            }
            row_cells[col_idx] = value;
        }

        if row_cells.iter().any(|c| !c.trim().is_empty()) {
            if row_cells.len() > max_cols {
                max_cols = row_cells.len();
            }
            raw_rows.push(row_cells);
        }
    }

    if raw_rows.is_empty() || max_cols == 0 {
        return Err(DoeError::ParseError(
            "Excel worksheet contains no non-empty rows".to_string(),
        ));
    }

    for row in &mut raw_rows {
        row.resize(max_cols, String::new());
    }

    let headers = raw_rows.remove(0);
    Ok(XlsxSheetPreview {
        sheet_name,
        headers,
        rows: raw_rows,
    })
}

fn push_escaped_csv_row(out: &mut String, cells: &[String]) {
    for (i, cell) in cells.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        let needs_quotes =
            cell.contains(',') || cell.contains('"') || cell.contains('\n') || cell.contains('\r');
        if needs_quotes {
            out.push('"');
            for ch in cell.chars() {
                if ch == '"' {
                    out.push_str("\"\"");
                } else {
                    out.push(ch);
                }
            }
            out.push('"');
        } else {
            out.push_str(cell);
        }
    }
    out.push('\n');
}

fn parse_point_type_str(raw: &str) -> PointType {
    match raw.trim().to_ascii_lowercase().as_str() {
        "factorial" => PointType::Factorial,
        "axial" => PointType::Axial,
        "center" | "centre" => PointType::Center,
        "vertex" => PointType::Vertex,
        "edge" => PointType::Edge,
        _ => PointType::Custom,
    }
}

/// Import the first worksheet of an `.xlsx` file into a [`DesignTable`].
///
/// - When `response_cols` is `None`, the last data column is treated as the response column.
/// - Automatically recognizes LuminaDOE-exported design sheets (`Std`, `Run`, `Block`, `PointType`,
///   ..., `Ignored`, `Note`) and preserves row metadata cleanly on round-trip import.
pub fn import_design_from_xlsx(
    bytes: &[u8],
    name: &str,
    response_cols: Option<&[usize]>,
) -> DoeResult<DesignTable> {
    let preview = inspect_xlsx(bytes)?;
    let num_cols = preview.headers.len();
    if preview.rows.is_empty() {
        return Err(DoeError::ParseError(
            "Excel worksheet contains a header row but no data rows".to_string(),
        ));
    }

    // Detect LuminaDOE exported design layout: Std, Run, Block, PointType, <data...>, [Ignored, Note]
    let has_exported_prefix = num_cols >= 6
        && preview.headers[0].trim().eq_ignore_ascii_case("Std")
        && preview.headers[1].trim().eq_ignore_ascii_case("Run")
        && preview.headers[2].trim().eq_ignore_ascii_case("Block")
        && preview.headers[3].trim().eq_ignore_ascii_case("PointType");
    let has_exported_suffix = has_exported_prefix
        && num_cols >= 8
        && preview.headers[num_cols - 2]
            .trim()
            .eq_ignore_ascii_case("Ignored")
        && preview.headers[num_cols - 1]
            .trim()
            .eq_ignore_ascii_case("Note");

    let data_start = 4usize;
    let data_end = if has_exported_suffix {
        num_cols - 2
    } else {
        num_cols
    };

    let use_exported_metadata = has_exported_prefix
        && data_end >= data_start + 2
        && match response_cols {
            None => true,
            Some(cols) => !cols.is_empty() && cols.iter().all(|&c| c >= data_start && c < data_end),
        };

    if use_exported_metadata {
        let proj_headers = preview.headers[data_start..data_end].to_vec();
        let proj_resp_cols: Vec<usize> = match response_cols {
            Some(cols) => cols.iter().map(|&c| c - data_start).collect(),
            None => vec![proj_headers.len() - 1],
        };

        let mut csv_buf = String::new();
        push_escaped_csv_row(&mut csv_buf, &proj_headers);
        for row in &preview.rows {
            let slice: Vec<String> = (data_start..data_end)
                .map(|c| row.get(c).cloned().unwrap_or_default())
                .collect();
            push_escaped_csv_row(&mut csv_buf, &slice);
        }

        let mut table = design_table_from_delimited_with_sep(&csv_buf, ',', name, &proj_resp_cols)?;

        // Restore Std, Run, Block, PointType, Ignored, Note metadata per row
        for (i, row) in preview.rows.iter().enumerate() {
            if let Some(rr) = table.rows.get_mut(i) {
                if let Ok(v) = row.first().map(|s| s.trim()).unwrap_or("").parse::<usize>() {
                    rr.std_order = v;
                }
                if let Ok(v) = row.get(1).map(|s| s.trim()).unwrap_or("").parse::<usize>() {
                    rr.run_order = v;
                }
                if let Ok(v) = row.get(2).map(|s| s.trim()).unwrap_or("").parse::<usize>() {
                    rr.block = v.max(1);
                }
                if let Some(pt) = row.get(3) {
                    rr.point_type = parse_point_type_str(pt);
                }
                if has_exported_suffix {
                    let ign = row.get(num_cols - 2).map(|s| s.trim()).unwrap_or("");
                    rr.ignored = ign.eq_ignore_ascii_case("true")
                        || ign == "1"
                        || ign.eq_ignore_ascii_case("yes");
                    rr.note = row.get(num_cols - 1).cloned().unwrap_or_default();
                }
            }
        }
        return Ok(table);
    }

    // Standard spreadsheet import: default to last column when response_cols is None.
    let resolved_resp_cols: Vec<usize> = match response_cols {
        Some(cols) => cols.to_vec(),
        None => {
            if num_cols < 2 {
                return Err(DoeError::InvalidInput(
                    "Excel sheet must contain at least 2 columns (1 factor + 1 response)"
                        .to_string(),
                ));
            }
            vec![num_cols - 1]
        }
    };

    let mut csv_buf = String::new();
    push_escaped_csv_row(&mut csv_buf, &preview.headers);
    for row in &preview.rows {
        push_escaped_csv_row(&mut csv_buf, row);
    }

    design_table_from_delimited_with_sep(&csv_buf, ',', name, &resolved_resp_cols)
}

// ============================================================================
// Unit Tests
// ============================================================================

#[cfg(test)]
mod tests {
    use super::*;
    use crate::anova::analyze_anova;
    use crate::coding::generate_terms_for_order;
    use crate::types::{
        AnalysisConfig, DesignKind, FactorDef, FactorType, ModelOrder, ResponseDef, RunRow,
    };

    fn sample_design_and_report() -> (DesignTable, AnovaReport) {
        let factors = vec![
            FactorDef::numeric("A", "Temperature", "°C", 60.0, 100.0),
            FactorDef::numeric("B", "Time", "min", 10.0, 30.0),
            FactorDef::categoric(
                "C",
                "Catalyst",
                "",
                vec!["Alpha".into(), "Beta".into()],
            ),
        ];
        let responses = vec![ResponseDef::new("R1", "Yield", "%")];
        let data: &[(f64, f64, &str, Option<f64>, bool, &str)] = &[
            (60.0, 10.0, "Alpha", Some(62.1), false, ""),
            (100.0, 10.0, "Alpha", Some(78.4), false, ""),
            (60.0, 30.0, "Alpha", Some(68.0), false, ""),
            (100.0, 30.0, "Alpha", Some(89.5), false, "peak run"),
            (60.0, 10.0, "Beta", Some(65.2), false, ""),
            (100.0, 10.0, "Beta", Some(82.0), false, ""),
            (60.0, 30.0, "Beta", Some(71.5), false, ""),
            (100.0, 30.0, "Beta", Some(93.1), false, "check <A & B>"),
            (80.0, 20.0, "Alpha", Some(75.0), false, "center 1"),
            (80.0, 20.0, "Beta", Some(78.2), false, "center 2"),
        ];

        let rows: Vec<RunRow> = data
            .iter()
            .enumerate()
            .map(|(i, &(a, b, c, y, ign, note))| RunRow {
                std_order: i + 1,
                run_order: data.len() - i,
                block: 1,
                point_type: if i >= 8 {
                    PointType::Center
                } else {
                    PointType::Factorial
                },
                factors: vec![
                    FactorValue::Numeric(a),
                    FactorValue::Numeric(b),
                    FactorValue::Categoric(c.to_string()),
                ],
                responses: vec![y],
                ignored: ign,
                note: note.to_string(),
            })
            .collect();

        let table = DesignTable {
            name: "Reactor Yield Study".to_string(),
            kind: DesignKind::TwoLevelFactorial,
            factors,
            responses,
            rows,
            notes: "Pilot batch".to_string(),
        };

        let terms = generate_terms_for_order(&table.factors, ModelOrder::TwoFI);
        let cfg = AnalysisConfig::new(0, terms);
        let report = analyze_anova(&table, &cfg).unwrap();
        (table, report)
    }

    #[test]
    fn cell_ref_and_column_letter_roundtrip() {
        assert_eq!(col_index_to_letters(0), "A");
        assert_eq!(col_index_to_letters(25), "Z");
        assert_eq!(col_index_to_letters(26), "AA");
        assert_eq!(col_index_to_letters(51), "AZ");
        assert_eq!(col_index_to_letters(52), "BA");
        assert_eq!(col_index_to_letters(701), "ZZ");
        assert_eq!(col_index_to_letters(702), "AAA");

        for idx in [0usize, 1, 25, 26, 27, 51, 52, 701, 702, 16383] {
            let ref_str = format!("{}42", col_index_to_letters(idx));
            assert_eq!(parse_cell_col_index(&ref_str), Some(idx));
        }
        assert_eq!(parse_cell_col_index("123"), None);
    }

    #[test]
    fn sanitize_excel_sheet_names() {
        let mut used = Vec::new();
        let n1 = sanitize_sheet_name("ANOVA - Yield: [%] / Test*?", &used);
        assert!(!n1.contains(':') && !n1.contains('[') && !n1.contains('/'));
        assert!(n1.chars().count() <= 31);
        used.push(n1.clone());

        // Duplicate gets numbered suffix and stays <= 31 chars
        let n2 = sanitize_sheet_name("ANOVA - Yield: [%] / Test*?", &used);
        assert_ne!(n1.to_ascii_lowercase(), n2.to_ascii_lowercase());
        assert!(n2.chars().count() <= 31);

        // Thai long sheet name truncates safely on char boundaries
        let thai = sanitize_sheet_name("การวิเคราะห์ความแปรปรวนของผลผลิตทั้งหมดประจำปี", &used);
        assert!(thai.chars().count() <= 31);
    }

    #[test]
    fn xlsx_export_xml_validity_and_reimport_roundtrip() {
        let (table, report) = sample_design_and_report();
        let xlsx_bytes = export_design_to_xlsx(&table, &[report]).unwrap();

        // Verify ZIP structure and XML well-formedness of EVERY OOXML part
        let zr = ZipReader::from_bytes(&xlsx_bytes).unwrap();
        for part in [
            "[Content_Types].xml",
            "_rels/.rels",
            "xl/workbook.xml",
            "xl/_rels/workbook.xml.rels",
            "xl/styles.xml",
            "xl/worksheets/sheet1.xml",
            "xl/worksheets/sheet2.xml",
        ] {
            assert!(zr.contains(part), "Missing OOXML part {}", part);
            let xml = zr.read_file_string(part).unwrap();
            assert!(
                parse_xml(&xml).is_ok(),
                "Part {} failed XML validation",
                part
            );
        }

        // Verify inspect_xlsx reads the design sheet cleanly
        let preview = inspect_xlsx(&xlsx_bytes).unwrap();
        assert_eq!(preview.sheet_name, "Design");
        assert_eq!(
            preview.headers,
            vec![
                "Std",
                "Run",
                "Block",
                "PointType",
                "Temperature",
                "Time",
                "Catalyst",
                "Yield",
                "Ignored",
                "Note"
            ]
        );
        assert_eq!(preview.rows.len(), 10);
        assert_eq!(preview.rows[7][9], "check <A & B>");

        // Verify full export -> reimport round-trip with response_cols = None
        let reimported = import_design_from_xlsx(&xlsx_bytes, "Reimported", None).unwrap();
        assert_eq!(reimported.factors.len(), 3);
        assert_eq!(reimported.responses.len(), 1);
        assert_eq!(reimported.rows.len(), 10);
        assert_eq!(reimported.factors[0].name, "Temperature");
        assert_eq!(
            reimported.factors[0].kind,
            FactorType::Numeric {
                low: 60.0,
                high: 100.0
            }
        );
        assert_eq!(
            reimported.factors[2].kind,
            FactorType::Categoric {
                levels: vec!["Alpha".into(), "Beta".into()]
            }
        );
        assert_eq!(reimported.rows[3].run_order, 7);
        assert_eq!(reimported.rows[8].point_type, PointType::Center);
        assert_eq!(reimported.rows[7].note, "check <A & B>");
        assert_eq!(reimported.rows[3].responses, vec![Some(89.5)]);
    }

    #[test]
    fn inspect_and_import_shared_strings_sparse_excel_sheet() {
        // Build an Excel-style workbook using sharedStrings.xml (including rich-text <r><t> and <rPh>)
        // plus sparse cell references (A1, B1, C1, D1 and missing response in row 3).
        let mut zw = ZipWriter::new();
        zw.add_text_file("[Content_Types].xml", &build_content_types_xml(1));
        zw.add_text_file("_rels/.rels", build_root_rels_xml());
        zw.add_text_file(
            "xl/workbook.xml",
            r#"<?xml version="1.0" encoding="UTF-8"?>
            <workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"
                      xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships">
              <sheets><sheet name="LabData" sheetId="1" r:id="rId1"/></sheets>
            </workbook>"#,
        );
        zw.add_text_file("xl/_rels/workbook.xml.rels", &build_workbook_rels_xml(1));
        zw.add_text_file(
            "xl/sharedStrings.xml",
            r#"<?xml version="1.0" encoding="UTF-8"?>
            <sst xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" count="5" uniqueCount="5">
              <si><t>Pressure</t></si>
              <si><r><t>Sol</t></r><r><t>vent</t></r><rPh sb="0" eb="1"><t>IGNORED</t></rPh></si>
              <si><t>Purity</t></si>
              <si><t>Water</t></si>
              <si><t>Ethanol</t></si>
            </sst>"#,
        );
        zw.add_text_file(
            "xl/worksheets/sheet1.xml",
            r#"<?xml version="1.0" encoding="UTF-8"?>
            <worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main">
              <sheetData>
                <row r="1">
                  <c r="A1" t="s"><v>0</v></c>
                  <c r="B1" t="s"><v>1</v></c>
                  <c r="C1" t="s"><v>2</v></c>
                </row>
                <row r="2">
                  <c r="A2"><v>2.5</v></c>
                  <c r="B2" t="s"><v>3</v></c>
                  <c r="C2"><v>98.4</v></c>
                </row>
                <row r="3">
                  <c r="A3"><v>5.0</v></c>
                  <c r="B3" t="s"><v>4</v></c>
                </row>
              </sheetData>
            </worksheet>"#,
        );

        let bytes = zw.finish();
        let preview = inspect_xlsx(&bytes).unwrap();
        assert_eq!(preview.sheet_name, "LabData");
        assert_eq!(preview.headers, vec!["Pressure", "Solvent", "Purity"]);
        assert_eq!(preview.rows.len(), 2);
        assert_eq!(preview.rows[1], vec!["5.0", "Ethanol", ""]);

        let table = import_design_from_xlsx(&bytes, "Lab Import", None).unwrap();
        assert_eq!(table.factors.len(), 2);
        assert_eq!(table.responses.len(), 1);
        assert_eq!(table.factors[1].name, "Solvent");
        assert_eq!(table.rows[0].responses, vec![Some(98.4)]);
        assert_eq!(table.rows[1].responses, vec![None]);
    }
}

//! Pure-Rust, zero-dependency Excel (`.xlsx` OOXML) workbook exporter & importer.
//!
//! - Export produces multi-sheet OOXML workbooks (`Design` sheet + one formatted sheet per
//!   [`AnovaReport`]) compatible with Microsoft Excel, LibreOffice Calc, and Google Sheets.
//! - Import reads both STORE and DEFLATE-compressed `.xlsx` files via [`crate::io::zip::ZipReader`]
//!   and parses XML parts via [`crate::io::dxpx::parse_xml`].

use std::collections::HashMap;

use crate::anova::{AlertSeverity, AnovaReport, AnovaRow};
use crate::error::{DoeError, DoeResult};
use crate::io::csv::design_table_from_delimited_with_sep;
use crate::io::dxpx::{parse_xml, XmlElement};
use crate::io::json::write_f64_fast;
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

const XML_SPECIAL_BYTE: [u8; 256] = {
    let mut lut = [0u8; 256];
    let mut i = 0usize;
    while i < 0x20 {
        lut[i] = 1;
        i += 1;
    }
    lut[b'\t' as usize] = 0;
    lut[b'\n' as usize] = 0;
    lut[b'\r' as usize] = 0;
    lut[b'&' as usize] = 1;
    lut[b'<' as usize] = 1;
    lut[b'>' as usize] = 1;
    lut[b'"' as usize] = 1;
    lut[b'\'' as usize] = 1;
    // Lead byte of U+FFFE (EF BF BE) and U+FFFF (EF BF BF)
    lut[0xEF] = 1;
    lut
};

const DEC_DIGITS_LUT: &[u8; 200] = b"\
    0001020304050607080910111213141516171819\
    2021222324252627282930313233343536373839\
    4041424344454647484950515253545556575859\
    6061626364656667686970717273747576777879\
    8081828384858687888990919293949596979899";

/// Write XML-escaped text directly into `out` using chunked slice copying,
/// stripping illegal XML 1.0 control characters (`< 0x20` except `\t\n\r`, plus `U+FFFE`/`U+FFFF`).
#[inline]
pub(crate) fn write_xml_escaped(input: &str, out: &mut String) {
    let bytes = input.as_bytes();
    let len = bytes.len();
    let mut chunk_start = 0usize;
    let mut i = 0usize;
    while i < len {
        let b = bytes[i];
        if XML_SPECIAL_BYTE[b as usize] != 0 {
            if b < 0x80 {
                if i > chunk_start {
                    out.push_str(&input[chunk_start..i]);
                }
                match b {
                    b'&' => out.push_str("&amp;"),
                    b'<' => out.push_str("&lt;"),
                    b'>' => out.push_str("&gt;"),
                    b'"' => out.push_str("&quot;"),
                    b'\'' => out.push_str("&apos;"),
                    _ => {} // illegal XML 1.0 control char (< 0x20) stripped
                }
                chunk_start = i + 1;
                i += 1;
            } else if i + 2 < len
                && bytes[i + 1] == 0xBF
                && (bytes[i + 2] == 0xBE || bytes[i + 2] == 0xBF)
            {
                if i > chunk_start {
                    out.push_str(&input[chunk_start..i]);
                }
                chunk_start = i + 3;
                i += 3;
            } else {
                i += 1;
            }
        } else {
            i += 1;
        }
    }
    if chunk_start < len {
        out.push_str(&input[chunk_start..]);
    }
}

/// Escape text for XML text nodes and attributes, stripping illegal XML 1.0 control characters.
#[cfg(test)]
pub(crate) fn escape_xml(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    write_xml_escaped(input, &mut out);
    out
}

/// Fast zero-allocation decimal writer for `usize` directly into `out`.
#[inline]
pub(crate) fn write_usize(mut v: usize, out: &mut String) {
    let mut buf = [0u8; 24];
    let mut pos = buf.len();
    while v >= 100 {
        let rem = (v % 100) * 2;
        v /= 100;
        pos -= 2;
        buf[pos] = DEC_DIGITS_LUT[rem];
        buf[pos + 1] = DEC_DIGITS_LUT[rem + 1];
    }
    if v >= 10 {
        let rem = v * 2;
        pos -= 2;
        buf[pos] = DEC_DIGITS_LUT[rem];
        buf[pos + 1] = DEC_DIGITS_LUT[rem + 1];
    } else {
        pos -= 1;
        buf[pos] = b'0' + (v as u8);
    }
    if let Ok(s) = std::str::from_utf8(&buf[pos..]) {
        out.push_str(s);
    }
}

#[inline]
fn write_xlsx_f64(val: f64, out: &mut String) {
    write_f64_fast(val, out);
}

/// Convert a 0-based column index to Excel column letters (`0 -> "A"`, `25 -> "Z"`, `26 -> "AA"`).
pub(crate) fn col_index_to_letters(col: usize) -> String {
    let mut buf = [0u8; 16];
    let mut pos = buf.len();
    let mut n = col + 1;
    while n > 0 {
        n -= 1;
        pos -= 1;
        buf[pos] = b'A' + (n % 26) as u8;
        n /= 26;
    }
    String::from_utf8_lossy(&buf[pos..]).into_owned()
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
// OOXML Shared String Table (`xl/sharedStrings.xml`)
// ============================================================================

struct SharedStringTable {
    index: HashMap<String, usize>,
    strings: Vec<String>,
    total_refs: usize,
}

impl SharedStringTable {
    fn new() -> Self {
        Self {
            index: HashMap::with_capacity(64),
            strings: Vec::with_capacity(64),
            total_refs: 0,
        }
    }

    #[inline]
    fn intern(&mut self, s: &str) -> usize {
        self.total_refs += 1;
        if let Some(&idx) = self.index.get(s) {
            return idx;
        }
        let idx = self.strings.len();
        let owned = s.to_string();
        self.strings.push(owned.clone());
        self.index.insert(owned, idx);
        idx
    }

    #[inline]
    fn record_ref(&mut self) {
        self.total_refs += 1;
    }

    fn is_empty(&self) -> bool {
        self.strings.is_empty()
    }

    fn to_xml(&self) -> String {
        let est_bytes: usize = 192
            + self
                .strings
                .iter()
                .map(|s| s.len() + 24)
                .sum::<usize>();
        let mut xml = String::with_capacity(est_bytes);
        xml.push_str(r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>"#);
        xml.push_str(r#"<sst xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" count=""#);
        write_usize(self.total_refs, &mut xml);
        xml.push_str(r#"" uniqueCount=""#);
        write_usize(self.strings.len(), &mut xml);
        xml.push_str(r#"">"#);
        for s in &self.strings {
            let preserve = s.starts_with(' ')
                || s.ends_with(' ')
                || s.contains('\n')
                || s.contains('\t');
            if preserve {
                xml.push_str(r#"<si><t xml:space="preserve">"#);
            } else {
                xml.push_str("<si><t>");
            }
            write_xml_escaped(s, &mut xml);
            xml.push_str("</t></si>");
        }
        xml.push_str("</sst>");
        xml
    }
}

#[inline]
fn write_cell_shared_str(
    xml: &mut String,
    col_letters: &str,
    row_num: usize,
    sst_idx: usize,
    style: u32,
) {
    xml.push_str(r#"<c r=""#);
    xml.push_str(col_letters);
    write_usize(row_num, xml);
    if style == 0 {
        xml.push_str(r#"" t="s"><v>"#);
    } else {
        xml.push_str(r#"" t="s" s=""#);
        write_usize(style as usize, xml);
        xml.push_str(r#""><v>"#);
    }
    write_usize(sst_idx, xml);
    xml.push_str("</v></c>");
}

#[inline]
fn write_cell_usize(
    xml: &mut String,
    col_letters: &str,
    row_num: usize,
    val: usize,
    style: u32,
) {
    xml.push_str(r#"<c r=""#);
    xml.push_str(col_letters);
    write_usize(row_num, xml);
    if style == 0 {
        xml.push_str(r#""><v>"#);
    } else {
        xml.push_str(r#"" s=""#);
        write_usize(style as usize, xml);
        xml.push_str(r#""><v>"#);
    }
    write_usize(val, xml);
    xml.push_str("</v></c>");
}

#[inline]
fn write_cell_f64(
    xml: &mut String,
    col_letters: &str,
    row_num: usize,
    val: f64,
    style: u32,
    sst: &mut SharedStringTable,
) {
    if val.is_finite() {
        xml.push_str(r#"<c r=""#);
        xml.push_str(col_letters);
        write_usize(row_num, xml);
        if style == 0 {
            xml.push_str(r#""><v>"#);
        } else {
            xml.push_str(r#"" s=""#);
            write_usize(style as usize, xml);
            xml.push_str(r#""><v>"#);
        }
        write_xlsx_f64(val, xml);
        xml.push_str("</v></c>");
    } else if val.is_infinite() {
        let s = if val.is_sign_positive() { "Inf" } else { "-Inf" };
        let idx = sst.intern(s);
        write_cell_shared_str(xml, col_letters, row_num, idx, STYLE_NORMAL);
    }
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

    fn into_xml(self, sst: &mut SharedStringTable) -> String {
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

        let col_letters: Vec<String> = (0..max_cols).map(col_index_to_letters).collect();
        let est_cap = 512 + max_cols * 60 + self.rows.len() * max_cols * 40;
        let mut xml = String::with_capacity(est_cap);
        xml.push_str(r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>"#);
        xml.push_str(
            r#"<worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main">"#,
        );

        // Column widths
        xml.push_str("<cols>");
        for (i, &w) in col_widths.iter().enumerate() {
            let col_1 = i + 1;
            xml.push_str(r#"<col min=""#);
            write_usize(col_1, &mut xml);
            xml.push_str(r#"" max=""#);
            write_usize(col_1, &mut xml);
            xml.push_str(r#"" width=""#);
            write_usize(w, &mut xml);
            xml.push_str(r#"" customWidth="1"/>"#);
        }
        xml.push_str("</cols>");

        xml.push_str("<sheetData>");
        for (r_idx, row) in self.rows.into_iter().enumerate() {
            let r_num = r_idx + 1;
            if row.is_empty() {
                continue;
            }
            xml.push_str(r#"<row r=""#);
            write_usize(r_num, &mut xml);
            xml.push_str(r#"">"#);
            for (c_idx, cell) in row.into_iter().enumerate() {
                let cl = &col_letters[c_idx];
                match cell {
                    XlsxCell::Empty => {}
                    XlsxCell::Number { val, style } => {
                        write_cell_f64(&mut xml, cl, r_num, val, style, sst);
                    }
                    XlsxCell::Text { text, style } => {
                        if text.is_empty() && style == STYLE_NORMAL {
                            continue;
                        }
                        let idx = sst.intern(&text);
                        write_cell_shared_str(&mut xml, cl, r_num, idx, style);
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

fn build_content_types_xml_with_sst(sheet_count: usize, has_shared_strings: bool) -> String {
    let mut xml = String::with_capacity(512 + sheet_count * 140);
    xml.push_str(r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>"#);
    xml.push_str(r#"<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">"#);
    xml.push_str(r#"<Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>"#);
    xml.push_str(r#"<Default Extension="xml" ContentType="application/xml"/>"#);
    xml.push_str(r#"<Override PartName="/xl/workbook.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml"/>"#);
    xml.push_str(r#"<Override PartName="/xl/styles.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.styles+xml"/>"#);
    if has_shared_strings {
        xml.push_str(r#"<Override PartName="/xl/sharedStrings.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.sharedStrings+xml"/>"#);
    }
    for idx in 1..=sheet_count {
        xml.push_str(r#"<Override PartName="/xl/worksheets/sheet"#);
        write_usize(idx, &mut xml);
        xml.push_str(r#".xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml"/>"#);
    }
    xml.push_str("</Types>");
    xml
}

#[cfg(test)]
fn build_content_types_xml(sheet_count: usize) -> String {
    build_content_types_xml_with_sst(sheet_count, false)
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
    let mut xml = String::with_capacity(256 + sheet_names.len() * 80);
    xml.push_str(r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>"#);
    xml.push_str(
        r#"<workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships">"#,
    );
    xml.push_str("<sheets>");
    for (i, name) in sheet_names.iter().enumerate() {
        let sheet_id = i + 1;
        xml.push_str(r#"<sheet name=""#);
        write_xml_escaped(name, &mut xml);
        xml.push_str(r#"" sheetId=""#);
        write_usize(sheet_id, &mut xml);
        xml.push_str(r#"" r:id="rId"#);
        write_usize(sheet_id, &mut xml);
        xml.push_str(r#""/>"#);
    }
    xml.push_str("</sheets>");
    xml.push_str("</workbook>");
    xml
}

fn build_workbook_rels_xml_with_sst(sheet_count: usize, has_shared_strings: bool) -> String {
    let mut xml = String::with_capacity(384 + sheet_count * 140);
    xml.push_str(r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>"#);
    xml.push_str(
        r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">"#,
    );
    for idx in 1..=sheet_count {
        xml.push_str(r#"<Relationship Id="rId"#);
        write_usize(idx, &mut xml);
        xml.push_str(r#"" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet"#);
        write_usize(idx, &mut xml);
        xml.push_str(r#".xml"/>"#);
    }
    xml.push_str(r#"<Relationship Id="rId"#);
    write_usize(sheet_count + 1, &mut xml);
    xml.push_str(r#"" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/styles" Target="styles.xml"/>"#);
    if has_shared_strings {
        xml.push_str(r#"<Relationship Id="rId"#);
        write_usize(sheet_count + 2, &mut xml);
        xml.push_str(r#"" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/sharedStrings" Target="sharedStrings.xml"/>"#);
    }
    xml.push_str("</Relationships>");
    xml
}

#[cfg(test)]
fn build_workbook_rels_xml(sheet_count: usize) -> String {
    build_workbook_rels_xml_with_sst(sheet_count, false)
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

#[inline]
fn point_type_slot(pt: PointType) -> usize {
    match pt {
        PointType::Factorial => 0,
        PointType::Axial => 1,
        PointType::Center => 2,
        PointType::Vertex => 3,
        PointType::Edge => 4,
        PointType::Custom => 5,
    }
}

fn build_design_sheet_xml(table: &DesignTable, sst: &mut SharedStringTable) -> String {
    let n_factors = table.factors.len();
    let n_responses = table.responses.len();
    let num_cols = 6 + n_factors + n_responses;

    // Pass 1: Compute column display widths directly with zero allocations.
    let mut col_widths = vec![10usize; num_cols];
    let update_width = |widths: &mut [usize], col: usize, display_w: usize| {
        let w = (display_w.min(60) + 3).min(48);
        if w > widths[col] {
            widths[col] = w;
        }
    };

    update_width(&mut col_widths, 0, "Std".len());
    update_width(&mut col_widths, 1, "Run".len());
    update_width(&mut col_widths, 2, "Block".len());
    update_width(&mut col_widths, 3, "PointType".len());
    for (fi, f) in table.factors.iter().enumerate() {
        let label = if f.name.trim().is_empty() { &f.id } else { &f.name };
        update_width(&mut col_widths, 4 + fi, label.chars().count());
    }
    for (ri, r) in table.responses.iter().enumerate() {
        let label = if r.name.trim().is_empty() { &r.id } else { &r.name };
        update_width(&mut col_widths, 4 + n_factors + ri, label.chars().count());
    }
    update_width(&mut col_widths, 4 + n_factors + n_responses, "Ignored".len());
    update_width(&mut col_widths, 5 + n_factors + n_responses, "Note".len());

    if !table.rows.is_empty() {
        // Std, Run, Block are always numeric (width 12 + 3 = 15)
        update_width(&mut col_widths, 0, 12);
        update_width(&mut col_widths, 1, 12);
        update_width(&mut col_widths, 2, 12);
    }
    let note_col = 5 + n_factors + n_responses;
    for row in &table.rows {
        update_width(&mut col_widths, 3, row.point_type.as_str().len());
        for fi in 0..n_factors {
            match row.factors.get(fi) {
                Some(FactorValue::Numeric(_)) => update_width(&mut col_widths, 4 + fi, 12),
                Some(FactorValue::Categoric(s)) => {
                    update_width(&mut col_widths, 4 + fi, s.chars().count());
                }
                None => {}
            }
        }
        for ri in 0..n_responses {
            if let Some(Some(v)) = row.responses.get(ri) {
                if v.is_finite() {
                    update_width(&mut col_widths, 4 + n_factors + ri, 12);
                } else if v.is_infinite() {
                    update_width(&mut col_widths, 4 + n_factors + ri, 4);
                }
            }
        }
        if !row.note.is_empty() {
            update_width(&mut col_widths, note_col, row.note.chars().count());
        }
    }

    let col_letters: Vec<String> = (0..num_cols).map(col_index_to_letters).collect();
    let est_cap = 512 + num_cols * 60 + (table.rows.len() + 1) * num_cols * 42;
    let mut xml = String::with_capacity(est_cap);

    xml.push_str(r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>"#);
    xml.push_str(r#"<worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main">"#);

    xml.push_str("<cols>");
    for (i, &w) in col_widths.iter().enumerate() {
        let col_1 = i + 1;
        xml.push_str(r#"<col min=""#);
        write_usize(col_1, &mut xml);
        xml.push_str(r#"" max=""#);
        write_usize(col_1, &mut xml);
        xml.push_str(r#"" width=""#);
        write_usize(w, &mut xml);
        xml.push_str(r#"" customWidth="1"/>"#);
    }
    xml.push_str("</cols><sheetData>");

    // Header row matching LuminaDOE CSV export convention for seamless re-import round-trip.
    xml.push_str(r#"<row r="1">"#);
    for (c_idx, label) in ["Std", "Run", "Block", "PointType"].iter().enumerate() {
        let idx = sst.intern(label);
        write_cell_shared_str(&mut xml, &col_letters[c_idx], 1, idx, STYLE_HEADER);
    }
    for (fi, f) in table.factors.iter().enumerate() {
        let label = if f.name.trim().is_empty() { &f.id } else { &f.name };
        let idx = sst.intern(label);
        write_cell_shared_str(&mut xml, &col_letters[4 + fi], 1, idx, STYLE_HEADER);
    }
    for (ri, r) in table.responses.iter().enumerate() {
        let label = if r.name.trim().is_empty() { &r.id } else { &r.name };
        let idx = sst.intern(label);
        write_cell_shared_str(
            &mut xml,
            &col_letters[4 + n_factors + ri],
            1,
            idx,
            STYLE_HEADER,
        );
    }
    let ignored_hdr_idx = sst.intern("Ignored");
    write_cell_shared_str(
        &mut xml,
        &col_letters[4 + n_factors + n_responses],
        1,
        ignored_hdr_idx,
        STYLE_HEADER,
    );
    let note_hdr_idx = sst.intern("Note");
    write_cell_shared_str(&mut xml, &col_letters[note_col], 1, note_hdr_idx, STYLE_HEADER);
    xml.push_str("</row>");

    // Cache frequently repeated shared string indices to avoid HashMap lookups per row.
    let mut pt_cache: [Option<usize>; 6] = [None; 6];
    let mut false_idx: Option<usize> = None;
    let mut true_idx: Option<usize> = None;
    let ign_col = 4 + n_factors + n_responses;

    for (r_idx, row) in table.rows.iter().enumerate() {
        let r_num = r_idx + 2;
        xml.push_str(r#"<row r=""#);
        write_usize(r_num, &mut xml);
        xml.push_str(r#"">"#);

        write_cell_usize(&mut xml, &col_letters[0], r_num, row.std_order, STYLE_NORMAL);
        write_cell_usize(&mut xml, &col_letters[1], r_num, row.run_order, STYLE_NORMAL);
        write_cell_usize(&mut xml, &col_letters[2], r_num, row.block, STYLE_NORMAL);

        let pt_slot = point_type_slot(row.point_type);
        let pt_sst_idx = match pt_cache[pt_slot] {
            Some(idx) => {
                sst.record_ref();
                idx
            }
            None => {
                let idx = sst.intern(row.point_type.as_str());
                pt_cache[pt_slot] = Some(idx);
                idx
            }
        };
        write_cell_shared_str(&mut xml, &col_letters[3], r_num, pt_sst_idx, STYLE_NORMAL);

        for fi in 0..n_factors {
            let cl = &col_letters[4 + fi];
            match row.factors.get(fi) {
                Some(FactorValue::Numeric(v)) => {
                    write_cell_f64(&mut xml, cl, r_num, *v, STYLE_NORMAL, sst);
                }
                Some(FactorValue::Categoric(s)) => {
                    if !s.is_empty() {
                        let idx = sst.intern(s);
                        write_cell_shared_str(&mut xml, cl, r_num, idx, STYLE_NORMAL);
                    }
                }
                None => {}
            }
        }
        for ri in 0..n_responses {
            if let Some(v) = row.responses.get(ri).copied().flatten() {
                write_cell_f64(
                    &mut xml,
                    &col_letters[4 + n_factors + ri],
                    r_num,
                    v,
                    STYLE_NORMAL,
                    sst,
                );
            }
        }

        let ign_sst_idx = if row.ignored {
            match true_idx {
                Some(idx) => {
                    sst.record_ref();
                    idx
                }
                None => {
                    let idx = sst.intern("true");
                    true_idx = Some(idx);
                    idx
                }
            }
        } else {
            match false_idx {
                Some(idx) => {
                    sst.record_ref();
                    idx
                }
                None => {
                    let idx = sst.intern("false");
                    false_idx = Some(idx);
                    idx
                }
            }
        };
        write_cell_shared_str(&mut xml, &col_letters[ign_col], r_num, ign_sst_idx, STYLE_NORMAL);

        if !row.note.is_empty() {
            let note_idx = sst.intern(&row.note);
            write_cell_shared_str(&mut xml, &col_letters[note_col], r_num, note_idx, STYLE_NORMAL);
        }

        xml.push_str("</row>");
    }

    xml.push_str("</sheetData></worksheet>");
    xml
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

fn build_anova_sheet_xml(
    table: &DesignTable,
    report: &AnovaReport,
    sst: &mut SharedStringTable,
) -> String {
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

    sb.into_xml(sst)
}

/// Export a [`DesignTable`] and zero or more [`AnovaReport`]s to a valid multi-sheet `.xlsx`
/// OOXML workbook byte vector.
pub fn export_design_to_xlsx(
    table: &DesignTable,
    reports: &[AnovaReport],
) -> DoeResult<Vec<u8>> {
    let mut sheet_names: Vec<String> = Vec::with_capacity(1 + reports.len());
    let mut sheet_xmls: Vec<String> = Vec::with_capacity(1 + reports.len());
    let mut sst = SharedStringTable::new();

    sheet_names.push(sanitize_sheet_name("Design", &sheet_names));
    sheet_xmls.push(build_design_sheet_xml(table, &mut sst));

    for (idx, report) in reports.iter().enumerate() {
        let raw_name = if report.response_name.trim().is_empty() {
            format!("ANOVA R{}", idx + 1)
        } else {
            format!("ANOVA - {}", report.response_name.trim())
        };
        let unique = sanitize_sheet_name(&raw_name, &sheet_names);
        sheet_names.push(unique);
        sheet_xmls.push(build_anova_sheet_xml(table, report, &mut sst));
    }

    let has_sst = !sst.is_empty();
    let mut zw = ZipWriter::new();
    zw.add_text_file(
        "[Content_Types].xml",
        &build_content_types_xml_with_sst(sheet_xmls.len(), has_sst),
    );
    zw.add_text_file("_rels/.rels", build_root_rels_xml());
    zw.add_text_file("xl/workbook.xml", &build_workbook_xml(&sheet_names));
    zw.add_text_file(
        "xl/_rels/workbook.xml.rels",
        &build_workbook_rels_xml_with_sst(sheet_xmls.len(), has_sst),
    );
    zw.add_text_file("xl/styles.xml", build_styles_xml());
    if has_sst {
        zw.add_text_file("xl/sharedStrings.xml", &sst.to_xml());
    }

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
        let proj_headers = &preview.headers[data_start..data_end];
        let proj_resp_cols: Vec<usize> = match response_cols {
            Some(cols) => cols.iter().map(|&c| c - data_start).collect(),
            None => vec![proj_headers.len() - 1],
        };

        let mut csv_buf = String::with_capacity((preview.rows.len() + 1) * (data_end - data_start) * 16);
        push_escaped_csv_row(&mut csv_buf, proj_headers);
        for row in &preview.rows {
            if row.len() >= data_end {
                push_escaped_csv_row(&mut csv_buf, &row[data_start..data_end]);
            } else {
                let slice: Vec<String> = (data_start..data_end)
                    .map(|c| row.get(c).cloned().unwrap_or_default())
                    .collect();
                push_escaped_csv_row(&mut csv_buf, &slice);
            }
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

    let mut csv_buf = String::with_capacity((preview.rows.len() + 1) * num_cols * 16);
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

    #[test]
    fn xlsx_500_row_export_and_shared_strings_roundtrip() {
        let factors = vec![
            FactorDef::numeric("A", "Temp", "C", 60.0, 100.0),
            FactorDef::numeric("B", "Time", "min", 10.0, 30.0),
            FactorDef::categoric("C", "Mode", "", vec!["Low".into(), "High".into()]),
        ];
        let responses = vec![ResponseDef::new("R1", "Yield", "%")];
        let rows: Vec<RunRow> = (0..500)
            .map(|i| RunRow {
                std_order: i + 1,
                run_order: 500 - i,
                block: (i % 2) + 1,
                point_type: if i % 25 == 0 {
                    PointType::Center
                } else {
                    PointType::Custom
                },
                factors: vec![
                    FactorValue::Numeric(60.0 + (i % 41) as f64),
                    FactorValue::Numeric(10.0 + ((i * 7) % 21) as f64),
                    FactorValue::Categoric(if i % 2 == 0 { "Low" } else { "High" }.into()),
                ],
                responses: vec![Some(75.25 + (i as f64) * 0.03125)],
                ignored: i == 499,
                note: if i == 10 {
                    "note <a & b> \"q\"\x01\u{FFFE}ok".to_string()
                } else {
                    String::new()
                },
            })
            .collect();
        let table = DesignTable {
            name: "500-Row XLSX".into(),
            kind: DesignKind::HistoricalData,
            factors,
            responses,
            rows,
            notes: String::new(),
        };

        let bytes = export_design_to_xlsx(&table, &[]).unwrap();
        let zr = ZipReader::from_bytes(&bytes).unwrap();
        assert!(zr.contains("xl/sharedStrings.xml"));
        for part in [
            "[Content_Types].xml",
            "_rels/.rels",
            "xl/workbook.xml",
            "xl/_rels/workbook.xml.rels",
            "xl/styles.xml",
            "xl/sharedStrings.xml",
            "xl/worksheets/sheet1.xml",
        ] {
            let xml = zr.read_file_string(part).unwrap();
            assert!(parse_xml(&xml).is_ok(), "Invalid XML in {part}");
        }

        let reimported = import_design_from_xlsx(&bytes, "Re500", None).unwrap();
        assert_eq!(reimported.rows.len(), 500);
        assert_eq!(reimported.factors.len(), 3);
        assert_eq!(reimported.responses.len(), 1);
        assert_eq!(reimported.rows[10].note, "note <a & b> \"q\"ok");
        assert!(reimported.rows[11].note.is_empty());
        assert!(reimported.rows[499].ignored);
        assert!(!reimported.rows[0].ignored);
        assert_eq!(reimported.rows[0].run_order, 500);
        assert_eq!(reimported.rows[25].point_type, PointType::Center);
    }
}

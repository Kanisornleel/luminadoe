use crate::error::{DoeError, DoeResult};
use crate::types::{
    factor_symbol, DesignKind, DesignTable, FactorDef, FactorType, FactorValue, PointType,
    ResponseDef, RunRow,
};

/// Parse RFC-4180 delimited text (CSV, TSV, semicolon-separated) into a 2D table of strings.
///
/// Properly handles:
/// - Leading UTF-8 BOM (`\u{FEFF}`)
/// - Quoted fields containing delimiters, newlines, and escaped doubled quotes (`""`)
/// - CRLF (`\r\n`), LF (`\n`), and bare CR (`\r`) line endings
/// - Trailing delimiters producing empty trailing cells
pub fn parse_delimited(input: &str, delimiter: char) -> Vec<Vec<String>> {
    let src = input.strip_prefix('\u{FEFF}').unwrap_or(input);
    let mut chars = src.chars().peekable();
    let mut rows: Vec<Vec<String>> = Vec::new();

    while chars.peek().is_some() {
        let mut row: Vec<String> = Vec::new();

        loop {
            let mut field = String::new();
            if chars.peek() == Some(&'"') {
                chars.next(); // opening quote
                while let Some(ch) = chars.next() {
                    if ch == '"' {
                        if chars.peek() == Some(&'"') {
                            chars.next(); // escaped quote
                            field.push('"');
                        } else {
                            break; // closing quote
                        }
                    } else {
                        field.push(ch);
                    }
                }
                // Consume any trailing characters before next delimiter or newline
                while let Some(&ch) = chars.peek() {
                    if ch == delimiter || ch == '\r' || ch == '\n' {
                        break;
                    }
                    chars.next();
                    field.push(ch);
                }
            } else {
                while let Some(&ch) = chars.peek() {
                    if ch == delimiter || ch == '\r' || ch == '\n' {
                        break;
                    }
                    chars.next();
                    field.push(ch);
                }
            }

            row.push(field);

            match chars.peek().copied() {
                Some(ch) if ch == delimiter => {
                    chars.next();
                    // Continue parsing next field in the same row (even if EOF follows)
                }
                Some('\r') => {
                    chars.next();
                    if chars.peek() == Some(&'\n') {
                        chars.next();
                    }
                    break;
                }
                Some('\n') => {
                    chars.next();
                    break;
                }
                None => break,
                _ => break,
            }
        }

        rows.push(row);
    }

    rows
}

/// Detect whether delimited text uses tab (`'\t'`), comma (`','`), or semicolon (`';'`).
///
/// Inspects up to the first 10 non-empty records (respecting double-quoted fields) and
/// prefers delimiters with a consistent non-zero count across records. Defaults to `','`.
pub fn detect_delimiter(input: &str) -> char {
    let src = input.strip_prefix('\u{FEFF}').unwrap_or(input);
    let candidates = ['\t', ',', ';'];

    // Collect per-record unquoted delimiter counts for up to 10 non-empty records.
    let mut counts_per_record: Vec<[usize; 3]> = Vec::new();
    let mut current = [0usize; 3];
    let mut has_non_ws = false;
    let mut in_quotes = false;
    let mut chars = src.chars().peekable();

    while let Some(ch) = chars.next() {
        if in_quotes {
            if ch == '"' {
                if chars.peek() == Some(&'"') {
                    chars.next();
                } else {
                    in_quotes = false;
                }
            }
            if !ch.is_whitespace() {
                has_non_ws = true;
            }
            continue;
        }

        match ch {
            '"' => {
                in_quotes = true;
                has_non_ws = true;
            }
            '\r' | '\n' => {
                if ch == '\r' && chars.peek() == Some(&'\n') {
                    chars.next();
                }
                if has_non_ws {
                    counts_per_record.push(current);
                    if counts_per_record.len() >= 10 {
                        break;
                    }
                }
                current = [0; 3];
                has_non_ws = false;
            }
            _ => {
                for (i, &cand) in candidates.iter().enumerate() {
                    if ch == cand {
                        current[i] += 1;
                    }
                }
                if !ch.is_whitespace() {
                    has_non_ws = true;
                }
            }
        }
    }
    if has_non_ws && counts_per_record.len() < 10 {
        counts_per_record.push(current);
    }

    if counts_per_record.is_empty() {
        return ',';
    }

    let mut best_delim = ',';
    let mut best_score: i64 = 0;

    // Order in `candidates` breaks exact ties in favor of `\t`, then `,`, then `;`.
    for (idx, &cand) in candidates.iter().enumerate() {
        let first = counts_per_record[0][idx];
        if first == 0 {
            continue;
        }
        let min_c = counts_per_record.iter().map(|r| r[idx]).min().unwrap_or(0);
        let max_c = counts_per_record.iter().map(|r| r[idx]).max().unwrap_or(0);
        let matching_first = counts_per_record
            .iter()
            .filter(|r| r[idx] == first)
            .count();

        let mut score: i64 = (matching_first as i64) * 100 + (first as i64) * 10;
        if min_c == max_c && min_c > 0 {
            score += 10_000;
        } else {
            let spread = (max_c - min_c) as i64;
            score -= spread * 50;
        }
        if cand == '\t' {
            score += 5;
        }

        if score > best_score {
            best_score = score;
            best_delim = cand;
        }
    }

    best_delim
}

fn escape_delimited_field(field: &str, delimiter: char) -> String {
    let needs_quotes = field.contains(delimiter)
        || field.contains('"')
        || field.contains('\n')
        || field.contains('\r');
    if !needs_quotes {
        return field.to_string();
    }
    let mut out = String::with_capacity(field.len() + 2);
    out.push('"');
    for ch in field.chars() {
        if ch == '"' {
            out.push_str("\"\"");
        } else {
            out.push(ch);
        }
    }
    out.push('"');
    out
}

fn format_number(v: f64) -> String {
    if !v.is_finite() {
        String::new()
    } else if v == 0.0 {
        "0".to_string()
    } else {
        v.to_string()
    }
}

fn push_csv_row(out: &mut String, fields: &[String], delimiter: char) {
    for (i, field) in fields.iter().enumerate() {
        if i > 0 {
            out.push(delimiter);
        }
        out.push_str(&escape_delimited_field(field, delimiter));
    }
    out.push('\n');
}

/// Export a `DesignTable` to RFC-4180 CSV or TSV text.
///
/// Columns: `Std`, `Run`, `Block`, `PointType`, `<Factor names...>`, `<Response names...>`,
/// `Ignored`, `Note`.
pub fn design_table_to_csv(table: &DesignTable, delimiter: char) -> String {
    let mut out = String::new();

    let mut header = Vec::with_capacity(6 + table.factors.len() + table.responses.len());
    header.push("Std".to_string());
    header.push("Run".to_string());
    header.push("Block".to_string());
    header.push("PointType".to_string());
    for f in &table.factors {
        let label = if f.name.is_empty() { &f.id } else { &f.name };
        header.push(label.to_string());
    }
    for r in &table.responses {
        let label = if r.name.is_empty() { &r.id } else { &r.name };
        header.push(label.to_string());
    }
    header.push("Ignored".to_string());
    header.push("Note".to_string());
    push_csv_row(&mut out, &header, delimiter);

    let mut cells = Vec::with_capacity(header.len());
    for row in &table.rows {
        cells.clear();
        cells.push(row.std_order.to_string());
        cells.push(row.run_order.to_string());
        cells.push(row.block.to_string());
        cells.push(row.point_type.as_str().to_string());

        for fi in 0..table.factors.len() {
            match row.factors.get(fi) {
                Some(FactorValue::Numeric(v)) => cells.push(format_number(*v)),
                Some(FactorValue::Categoric(s)) => cells.push(s.clone()),
                None => cells.push(String::new()),
            }
        }

        for ri in 0..table.responses.len() {
            match row.responses.get(ri).copied().flatten() {
                Some(v) => cells.push(format_number(v)),
                None => cells.push(String::new()),
            }
        }

        cells.push(if row.ignored {
            "true".to_string()
        } else {
            "false".to_string()
        });
        cells.push(row.note.clone());

        push_csv_row(&mut out, &cells, delimiter);
    }

    out
}

fn is_missing_response_cell(cell: &str) -> bool {
    let t = cell.trim();
    t.is_empty()
        || t.eq_ignore_ascii_case("na")
        || t.eq_ignore_ascii_case("n/a")
        || t.eq_ignore_ascii_case("null")
        || t.eq_ignore_ascii_case("nan")
        || t.eq_ignore_ascii_case("none")
        || t.eq_ignore_ascii_case("missing")
        || t == "-"
        || t == "."
}

/// Import a delimited table (auto-detecting `\t`, `,`, or `;`) as a `DesignKind::HistoricalData`
/// `DesignTable`.
///
/// - Columns listed in `response_cols` become `ResponseDef` columns (missing values such as
///   `""`, `"NA"`, `"N/A"`, `"null"`, `"NaN"`, `"-"` become `None`).
/// - All remaining columns become `FactorDef` columns; numeric vs. categoric type is
///   auto-inferred, with numeric `low`/`high` bounds computed from the observed range.
pub fn design_table_from_delimited(
    input: &str,
    name: &str,
    response_cols: &[usize],
) -> DoeResult<DesignTable> {
    let delimiter = detect_delimiter(input);
    design_table_from_delimited_with_sep(input, delimiter, name, response_cols)
}

/// Same as [`design_table_from_delimited`] but using an explicit column delimiter.
pub fn design_table_from_delimited_with_sep(
    input: &str,
    delimiter: char,
    name: &str,
    response_cols: &[usize],
) -> DoeResult<DesignTable> {
    let raw_rows: Vec<Vec<String>> = parse_delimited(input, delimiter)
        .into_iter()
        .filter(|row| row.iter().any(|cell| !cell.trim().is_empty()))
        .collect();

    if raw_rows.is_empty() {
        return Err(DoeError::ParseError(
            "Delimited input is empty".to_string(),
        ));
    }

    let header = &raw_rows[0];
    let num_cols = header.len();
    if num_cols == 0 {
        return Err(DoeError::ParseError(
            "Delimited header row has no columns".to_string(),
        ));
    }

    let data_rows = &raw_rows[1..];
    if data_rows.is_empty() {
        return Err(DoeError::ParseError(
            "Delimited input contains a header but no data rows".to_string(),
        ));
    }

    // Deduplicate response_cols while preserving caller-specified order and validating bounds.
    let mut resp_col_indices: Vec<usize> = Vec::with_capacity(response_cols.len());
    for &col in response_cols {
        if col >= num_cols {
            return Err(DoeError::InvalidInput(format!(
                "Response column index {} is out of bounds for {} columns",
                col, num_cols
            )));
        }
        if !resp_col_indices.contains(&col) {
            resp_col_indices.push(col);
        }
    }

    let factor_col_indices: Vec<usize> = (0..num_cols)
        .filter(|c| !resp_col_indices.contains(c))
        .collect();
    if factor_col_indices.is_empty() {
        return Err(DoeError::InvalidInput(
            "At least one factor column is required".to_string(),
        ));
    }

    // Helper to fetch a trimmed cell from a possibly short row.
    fn cell_at(row: &[String], col: usize) -> &str {
        row.get(col).map(|s| s.trim()).unwrap_or("")
    }

    // Infer factor definitions and parse per-column values.
    let mut factors: Vec<FactorDef> = Vec::with_capacity(factor_col_indices.len());
    let mut factor_columns: Vec<Vec<FactorValue>> = Vec::with_capacity(factor_col_indices.len());

    for (fi, &col) in factor_col_indices.iter().enumerate() {
        let raw_header = header[col].trim();
        let id = factor_symbol(fi);
        let col_name = if raw_header.is_empty() {
            format!("Factor {}", id)
        } else {
            raw_header.to_string()
        };

        let mut all_numeric = true;
        let mut parsed_nums: Vec<f64> = Vec::with_capacity(data_rows.len());
        let mut raw_strings: Vec<String> = Vec::with_capacity(data_rows.len());

        for (ri, row) in data_rows.iter().enumerate() {
            let cell = cell_at(row, col);
            if cell.is_empty() {
                return Err(DoeError::ParseError(format!(
                    "Missing factor value at data row {}, column '{}'",
                    ri + 1,
                    col_name
                )));
            }
            if all_numeric {
                match cell.parse::<f64>() {
                    Ok(v) if v.is_finite() => parsed_nums.push(v),
                    _ => all_numeric = false,
                }
            }
            raw_strings.push(cell.to_string());
        }

        if all_numeric {
            let mut low = f64::INFINITY;
            let mut high = f64::NEG_INFINITY;
            for &v in &parsed_nums {
                if v < low {
                    low = v;
                }
                if v > high {
                    high = v;
                }
            }
            factors.push(FactorDef {
                id,
                name: col_name,
                units: String::new(),
                kind: FactorType::Numeric { low, high },
            });
            factor_columns.push(parsed_nums.into_iter().map(FactorValue::Numeric).collect());
        } else {
            let mut levels: Vec<String> = Vec::new();
            for s in &raw_strings {
                if !levels.contains(s) {
                    levels.push(s.clone());
                }
            }
            factors.push(FactorDef {
                id,
                name: col_name,
                units: String::new(),
                kind: FactorType::Categoric { levels },
            });
            factor_columns.push(raw_strings.into_iter().map(FactorValue::Categoric).collect());
        }
    }

    // Build response definitions and parse response values.
    let mut responses: Vec<ResponseDef> = Vec::with_capacity(resp_col_indices.len());
    let mut response_columns: Vec<Vec<Option<f64>>> = Vec::with_capacity(resp_col_indices.len());

    for (ri, &col) in resp_col_indices.iter().enumerate() {
        let raw_header = header[col].trim();
        let id = format!("R{}", ri + 1);
        let col_name = if raw_header.is_empty() {
            format!("Response {}", ri + 1)
        } else {
            raw_header.to_string()
        };
        responses.push(ResponseDef::new(id, col_name.clone(), ""));

        let mut col_vals = Vec::with_capacity(data_rows.len());
        for (row_idx, row) in data_rows.iter().enumerate() {
            let cell = cell_at(row, col);
            if is_missing_response_cell(cell) {
                col_vals.push(None);
            } else {
                let v = cell.parse::<f64>().map_err(|_| {
                    DoeError::ParseError(format!(
                        "Invalid numeric response '{}' at data row {}, column '{}'",
                        cell,
                        row_idx + 1,
                        col_name
                    ))
                })?;
                if !v.is_finite() {
                    return Err(DoeError::ParseError(format!(
                        "Non-finite numeric response '{}' at data row {}, column '{}'",
                        cell,
                        row_idx + 1,
                        col_name
                    )));
                }
                col_vals.push(Some(v));
            }
        }
        response_columns.push(col_vals);
    }

    // Assemble RunRows.
    let mut rows = Vec::with_capacity(data_rows.len());
    for row_idx in 0..data_rows.len() {
        let row_factors: Vec<FactorValue> = factor_columns
            .iter()
            .map(|col| col[row_idx].clone())
            .collect();
        let row_responses: Vec<Option<f64>> =
            response_columns.iter().map(|col| col[row_idx]).collect();
        rows.push(RunRow {
            std_order: row_idx + 1,
            run_order: row_idx + 1,
            block: 1,
            point_type: PointType::Custom,
            factors: row_factors,
            responses: row_responses,
            ignored: false,
            note: String::new(),
        });
    }

    Ok(DesignTable {
        name: name.to_string(),
        kind: DesignKind::HistoricalData,
        factors,
        responses,
        rows,
        notes: String::new(),
    })
}

/// Re-import a CSV/TSV file originally exported by [`design_table_to_csv`], preserving
/// `Std`, `Run`, `Block`, `PointType`, `Ignored`, and `Note` metadata columns.
/// `num_responses` specifies how many trailing data columns before `Ignored`/`Note` are responses.
pub fn design_table_from_exported_csv(
    input: &str,
    name: &str,
    num_responses: usize,
) -> DoeResult<DesignTable> {
    let delimiter = detect_delimiter(input);
    let raw_rows: Vec<Vec<String>> = parse_delimited(input, delimiter)
        .into_iter()
        .filter(|row| row.iter().any(|cell| !cell.trim().is_empty()))
        .collect();
    if raw_rows.len() < 2 {
        return Err(DoeError::ParseError(
            "Exported CSV must contain header and at least one data row".into(),
        ));
    }
    let header = &raw_rows[0];
    let has_prefix = header.len() >= 6
        && header[0].trim().eq_ignore_ascii_case("Std")
        && header[1].trim().eq_ignore_ascii_case("Run")
        && header[2].trim().eq_ignore_ascii_case("Block")
        && header[3].trim().eq_ignore_ascii_case("PointType");
    if !has_prefix {
        return Err(DoeError::ParseError(
            "Header does not match LuminaDOE exported CSV format (Std,Run,Block,PointType,...)".into(),
        ));
    }
    let has_suffix = header.len() >= 7
        && header[header.len() - 2].trim().eq_ignore_ascii_case("Ignored")
        && header[header.len() - 1].trim().eq_ignore_ascii_case("Note");
    let data_end = if has_suffix { header.len() - 2 } else { header.len() };
    let data_start = 4usize;
    let total_data_cols = data_end.saturating_sub(data_start);
    if total_data_cols <= num_responses {
        return Err(DoeError::InvalidInput(
            "Not enough factor columns in exported CSV".into(),
        ));
    }
    let num_factors = total_data_cols - num_responses;

    // Project factor + response columns into a clean table and reuse delimited importer
    let mut projected = String::new();
    let proj_header: Vec<String> = header[data_start..data_end].to_vec();
    push_csv_row(&mut projected, &proj_header, delimiter);
    for row in &raw_rows[1..] {
        let mut cells = Vec::with_capacity(total_data_cols);
        for c in data_start..data_end {
            cells.push(row.get(c).cloned().unwrap_or_default());
        }
        push_csv_row(&mut projected, &cells, delimiter);
    }
    let resp_cols: Vec<usize> = (num_factors..total_data_cols).collect();
    let mut table = design_table_from_delimited_with_sep(&projected, delimiter, name, &resp_cols)?;

    // Restore Std, Run, Block, PointType, Ignored, Note per row
    for (i, row) in raw_rows[1..].iter().enumerate() {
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
            rr.point_type = match row.get(3).map(|s| s.trim()).unwrap_or("") {
                "Factorial" => PointType::Factorial,
                "Axial" => PointType::Axial,
                "Center" => PointType::Center,
                "Vertex" => PointType::Vertex,
                "Edge" => PointType::Edge,
                _ => PointType::Custom,
            };
            if has_suffix {
                let ign = row.get(header.len() - 2).map(|s| s.trim()).unwrap_or("");
                rr.ignored = ign.eq_ignore_ascii_case("true") || ign == "1" || ign.eq_ignore_ascii_case("yes");
                rr.note = row.get(header.len() - 1).cloned().unwrap_or_default();
            }
        }
    }

    Ok(table)
}

/// Parse tab-delimited spreadsheet clipboard text (e.g., direct Excel / Google Sheets copy-paste)
/// into a 2D matrix of strings. Trailing completely empty rows are stripped while internal empty
/// cells/rows are preserved for accurate column alignment.
pub fn parse_clipboard_matrix(tsv: &str) -> Vec<Vec<String>> {
    let mut rows = parse_delimited(tsv, '\t');
    while let Some(last) = rows.last() {
        if last.iter().all(|c| c.is_empty()) {
            rows.pop();
        } else {
            break;
        }
    }
    rows
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_delimited_rfc4180() {
        let csv = "\u{FEFF}Name,Note,Val\r\n\"Smith, John\",\"Said \"\"hi\"\"\",12.5\r\n\"Line1\nLine2\",,\r\n";
        let rows = parse_delimited(csv, ',');
        assert_eq!(rows.len(), 3);
        assert_eq!(rows[0], vec!["Name", "Note", "Val"]);
        assert_eq!(rows[1], vec!["Smith, John", "Said \"hi\"", "12.5"]);
        assert_eq!(rows[2], vec!["Line1\nLine2", "", ""]);
    }

    #[test]
    fn detect_delimiter_variants() {
        assert_eq!(detect_delimiter("A\tB\tY\n1\t2\t3\n4\t5\t6"), '\t');
        assert_eq!(detect_delimiter("A,B,Y\n1,2,3\n4,5,6"), ',');
        assert_eq!(detect_delimiter("A;B;Y\n1,5;2,5;3,5\n4,0;5,0;6,0"), ';');
        assert_eq!(detect_delimiter("A\tB\tNote\n1\t2\t\"a, b, c\""), '\t');
        assert_eq!(detect_delimiter("SingleColumn\n1\n2"), ',');
    }

    #[test]
    fn import_and_export_delimited() {
        let tsv = "Temp\tCatalyst\tYield\tPurity\n\
                   100\tNone\t75.2\t98.1\n\
                   150\tCatA\tNA\t-\n\
                   200\tCatB\t88.4\tnull\n\
                   125\tNone\t\t99.0\n";

        let table = design_table_from_delimited(tsv, "Historical Import", &[2, 3]).unwrap();
        assert_eq!(table.kind, DesignKind::HistoricalData);
        assert_eq!(table.factors.len(), 2);
        assert_eq!(table.responses.len(), 2);
        assert_eq!(table.rows.len(), 4);

        assert_eq!(
            table.factors[0].kind,
            FactorType::Numeric {
                low: 100.0,
                high: 200.0
            }
        );
        assert_eq!(
            table.factors[1].kind,
            FactorType::Categoric {
                levels: vec!["None".into(), "CatA".into(), "CatB".into()]
            }
        );
        assert_eq!(table.rows[0].responses, vec![Some(75.2), Some(98.1)]);
        assert_eq!(table.rows[1].responses, vec![None, None]);
        assert_eq!(table.rows[2].responses, vec![Some(88.4), None]);
        assert_eq!(table.rows[3].responses, vec![None, Some(99.0)]);

        let exported = design_table_to_csv(&table, ',');
        let parsed = parse_delimited(&exported, ',');
        assert_eq!(
            parsed[0],
            vec![
                "Std",
                "Run",
                "Block",
                "PointType",
                "Temp",
                "Catalyst",
                "Yield",
                "Purity",
                "Ignored",
                "Note"
            ]
        );
        assert_eq!(parsed.len(), 5);
        assert_eq!(parsed[2][6], ""); // missing response exported empty
    }

    #[test]
    fn clipboard_matrix_excel_paste() {
        let clip = "10.5\t20.0\r\n30.0\t\r\n\"multi\nline\"\t\"a\"\"b\"\r\n\r\n";
        let mat = parse_clipboard_matrix(clip);
        assert_eq!(
            mat,
            vec![
                vec!["10.5", "20.0"],
                vec!["30.0", ""],
                vec!["multi\nline", "a\"b"],
            ]
        );
    }

    #[test]
    fn csv_errors_and_escaping() {
        // Out-of-bounds response col
        assert!(matches!(
            design_table_from_delimited("A,Y\n1,2", "T", &[5]),
            Err(DoeError::InvalidInput(_))
        ));
        // All columns as responses -> no factor columns
        assert!(matches!(
            design_table_from_delimited("A,Y\n1,2", "T", &[0, 1]),
            Err(DoeError::InvalidInput(_))
        ));
        // Missing factor cell
        assert!(matches!(
            design_table_from_delimited("A,Y\n,2", "T", &[1]),
            Err(DoeError::ParseError(_))
        ));
        // Non-finite response string
        assert!(matches!(
            design_table_from_delimited("A,Y\n1,inf", "T", &[1]),
            Err(DoeError::ParseError(_))
        ));

        // Escaping quotes, commas, newlines in Note during export
        let mut table = design_table_from_delimited("X,Y\n1,10\n2,20", "Esc", &[1]).unwrap();
        table.rows[0].note = "check \"A\", line\n2".into();
        let out = design_table_to_csv(&table, ',');
        let reparsed = parse_delimited(&out, ',');
        assert_eq!(reparsed[1][7], "check \"A\", line\n2");
    }
}

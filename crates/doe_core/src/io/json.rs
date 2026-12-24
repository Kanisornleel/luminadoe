use std::fmt::Write as _;

use crate::error::{DoeError, DoeResult};
use crate::types::{
    AnalysisConfig, DesignKind, DesignTable, FactorDef, FactorType, FactorValue, ModelTerm,
    PointType, ResponseDef, RunRow, SumOfSquaresType, TransformSpec,
};

/// Current `.doex` project format version.
pub const DOEX_FORMAT_VERSION: &str = "1.0";

const MAX_JSON_DEPTH: usize = 256;

/// Zero-dependency JSON value representation (RFC 8259).
#[derive(Debug, Clone, PartialEq)]
pub enum JsonValue {
    Null,
    Bool(bool),
    Number(f64),
    String(String),
    Array(Vec<JsonValue>),
    Object(Vec<(String, JsonValue)>),
}

impl JsonValue {
    pub fn is_null(&self) -> bool {
        matches!(self, JsonValue::Null)
    }

    pub fn as_str(&self) -> Option<&str> {
        match self {
            JsonValue::String(s) => Some(s.as_str()),
            _ => None,
        }
    }

    pub fn as_f64(&self) -> Option<f64> {
        match self {
            JsonValue::Number(n) if n.is_finite() => Some(*n),
            _ => None,
        }
    }

    pub fn as_u64(&self) -> Option<u64> {
        let n = self.as_f64()?;
        if n >= 0.0 && n.fract() == 0.0 && n <= (u64::MAX as f64) {
            Some(n as u64)
        } else {
            None
        }
    }

    pub fn as_usize(&self) -> Option<usize> {
        let u = self.as_u64()?;
        usize::try_from(u).ok()
    }

    pub fn as_bool(&self) -> Option<bool> {
        match self {
            JsonValue::Bool(b) => Some(*b),
            _ => None,
        }
    }

    pub fn as_array(&self) -> Option<&[JsonValue]> {
        match self {
            JsonValue::Array(arr) => Some(arr.as_slice()),
            _ => None,
        }
    }

    pub fn as_object(&self) -> Option<&[(String, JsonValue)]> {
        match self {
            JsonValue::Object(entries) => Some(entries.as_slice()),
            _ => None,
        }
    }

    /// Look up a field by key in a JSON object (last-key-wins if duplicates exist).
    pub fn get(&self, key: &str) -> Option<&JsonValue> {
        match self {
            JsonValue::Object(entries) => entries
                .iter()
                .rev()
                .find(|(k, _)| k == key)
                .map(|(_, v)| v),
            _ => None,
        }
    }

    /// Mutable lookup of a field by key in a JSON object.
    pub fn get_mut(&mut self, key: &str) -> Option<&mut JsonValue> {
        match self {
            JsonValue::Object(entries) => entries
                .iter_mut()
                .rev()
                .find(|(k, _)| k == key)
                .map(|(_, v)| v),
            _ => None,
        }
    }

    /// Serialize this value to compact RFC 8259 JSON.
    pub fn to_json_string(&self) -> String {
        to_json_string(self)
    }

    /// Serialize this value to indented (2-space) RFC 8259 JSON.
    pub fn to_json_pretty(&self) -> String {
        to_json_pretty(self)
    }
}

impl From<bool> for JsonValue {
    fn from(b: bool) -> Self {
        JsonValue::Bool(b)
    }
}

impl From<f64> for JsonValue {
    fn from(n: f64) -> Self {
        if n.is_finite() {
            JsonValue::Number(n)
        } else {
            JsonValue::Null
        }
    }
}

impl From<usize> for JsonValue {
    fn from(n: usize) -> Self {
        JsonValue::Number(n as f64)
    }
}

impl From<u64> for JsonValue {
    fn from(n: u64) -> Self {
        JsonValue::Number(n as f64)
    }
}

impl From<i64> for JsonValue {
    fn from(n: i64) -> Self {
        JsonValue::Number(n as f64)
    }
}

impl From<String> for JsonValue {
    fn from(s: String) -> Self {
        JsonValue::String(s)
    }
}

impl From<&str> for JsonValue {
    fn from(s: &str) -> Self {
        JsonValue::String(s.to_string())
    }
}

impl From<Vec<JsonValue>> for JsonValue {
    fn from(arr: Vec<JsonValue>) -> Self {
        JsonValue::Array(arr)
    }
}

// ---------------------------------------------------------------------------
// RFC-8259 Serializer
// ---------------------------------------------------------------------------

/// Serialize a `JsonValue` to compact RFC-8259 JSON.
/// Non-finite floats (`NaN`, `Infinity`, `-Infinity`) are serialized safely as `null`.
pub fn to_json_string(value: &JsonValue) -> String {
    let mut out = String::new();
    write_json_compact(value, &mut out);
    out
}

/// Serialize a `JsonValue` to pretty-printed (2-space indented) RFC-8259 JSON.
/// Non-finite floats (`NaN`, `Infinity`, `-Infinity`) are serialized safely as `null`.
pub fn to_json_pretty(value: &JsonValue) -> String {
    let mut out = String::new();
    write_json_pretty(value, &mut out, 0);
    out
}

fn write_json_string_escaped(s: &str, out: &mut String) {
    out.push('"');
    for ch in s.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\u{0008}' => out.push_str("\\b"),
            '\u{000C}' => out.push_str("\\f"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => {
                let _ = write!(out, "\\u{:04x}", c as u32);
            }
            c => out.push(c),
        }
    }
    out.push('"');
}

fn write_json_number(n: f64, out: &mut String) {
    if !n.is_finite() {
        out.push_str("null");
    } else if n == 0.0 {
        out.push('0');
    } else {
        let _ = write!(out, "{}", n);
    }
}

fn write_json_compact(value: &JsonValue, out: &mut String) {
    match value {
        JsonValue::Null => out.push_str("null"),
        JsonValue::Bool(true) => out.push_str("true"),
        JsonValue::Bool(false) => out.push_str("false"),
        JsonValue::Number(n) => write_json_number(*n, out),
        JsonValue::String(s) => write_json_string_escaped(s, out),
        JsonValue::Array(items) => {
            out.push('[');
            for (i, item) in items.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                write_json_compact(item, out);
            }
            out.push(']');
        }
        JsonValue::Object(entries) => {
            out.push('{');
            for (i, (k, v)) in entries.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                write_json_string_escaped(k, out);
                out.push(':');
                write_json_compact(v, out);
            }
            out.push('}');
        }
    }
}

fn write_indent(out: &mut String, depth: usize) {
    for _ in 0..depth {
        out.push_str("  ");
    }
}

fn write_json_pretty(value: &JsonValue, out: &mut String, depth: usize) {
    match value {
        JsonValue::Null => out.push_str("null"),
        JsonValue::Bool(true) => out.push_str("true"),
        JsonValue::Bool(false) => out.push_str("false"),
        JsonValue::Number(n) => write_json_number(*n, out),
        JsonValue::String(s) => write_json_string_escaped(s, out),
        JsonValue::Array(items) => {
            if items.is_empty() {
                out.push_str("[]");
                return;
            }
            out.push_str("[\n");
            for (i, item) in items.iter().enumerate() {
                if i > 0 {
                    out.push_str(",\n");
                }
                write_indent(out, depth + 1);
                write_json_pretty(item, out, depth + 1);
            }
            out.push('\n');
            write_indent(out, depth);
            out.push(']');
        }
        JsonValue::Object(entries) => {
            if entries.is_empty() {
                out.push_str("{}");
                return;
            }
            out.push_str("{\n");
            for (i, (k, v)) in entries.iter().enumerate() {
                if i > 0 {
                    out.push_str(",\n");
                }
                write_indent(out, depth + 1);
                write_json_string_escaped(k, out);
                out.push_str(": ");
                write_json_pretty(v, out, depth + 1);
            }
            out.push('\n');
            write_indent(out, depth);
            out.push('}');
        }
    }
}

// ---------------------------------------------------------------------------
// RFC-8259 Recursive-Descent Parser
// ---------------------------------------------------------------------------

/// Parse an RFC-8259 JSON document into a `JsonValue`.
pub fn parse_json(input: &str) -> DoeResult<JsonValue> {
    let trimmed = input.strip_prefix('\u{FEFF}').unwrap_or(input);
    let mut parser = JsonParser::new(trimmed);
    parser.skip_ws();
    let value = parser.parse_value(0)?;
    parser.skip_ws();
    if parser.pos < parser.bytes.len() {
        return Err(parser.err("Unexpected trailing characters after JSON root value"));
    }
    Ok(value)
}

struct JsonParser<'a> {
    src: &'a str,
    bytes: &'a [u8],
    pos: usize,
}

impl<'a> JsonParser<'a> {
    fn new(src: &'a str) -> Self {
        Self {
            src,
            bytes: src.as_bytes(),
            pos: 0,
        }
    }

    fn err(&self, msg: impl Into<String>) -> DoeError {
        let (line, col) = self.line_col();
        DoeError::ParseError(format!(
            "JSON error at line {}, column {}: {}",
            line,
            col,
            msg.into()
        ))
    }

    fn line_col(&self) -> (usize, usize) {
        let mut line = 1usize;
        let mut col = 1usize;
        let mut limit = self.pos.min(self.src.len());
        while limit > 0 && !self.src.is_char_boundary(limit) {
            limit -= 1;
        }
        for ch in self.src[..limit].chars() {
            if ch == '\n' {
                line += 1;
                col = 1;
            } else {
                col += 1;
            }
        }
        (line, col)
    }

    fn peek(&self) -> Option<u8> {
        self.bytes.get(self.pos).copied()
    }

    fn skip_ws(&mut self) {
        while let Some(b) = self.peek() {
            match b {
                b' ' | b'\t' | b'\n' | b'\r' => self.pos += 1,
                _ => break,
            }
        }
    }

    fn parse_value(&mut self, depth: usize) -> DoeResult<JsonValue> {
        if depth > MAX_JSON_DEPTH {
            return Err(self.err("Maximum JSON nesting depth exceeded"));
        }
        self.skip_ws();
        let Some(b) = self.peek() else {
            return Err(self.err("Unexpected end of input"));
        };
        match b {
            b'n' => self.parse_null(),
            b't' => self.parse_true(),
            b'f' => self.parse_false(),
            b'"' => self.parse_string().map(JsonValue::String),
            b'[' => self.parse_array(depth + 1),
            b'{' => self.parse_object(depth + 1),
            b'-' | b'0'..=b'9' => self.parse_number(),
            _ => Err(self.err(format!("Unexpected character '{}'", b as char))),
        }
    }

    fn expect_literal(&mut self, lit: &[u8]) -> DoeResult<()> {
        if self.bytes.get(self.pos..self.pos + lit.len()) == Some(lit) {
            self.pos += lit.len();
            Ok(())
        } else {
            let expected = std::str::from_utf8(lit).unwrap_or("?");
            Err(self.err(format!("Expected '{}'", expected)))
        }
    }

    fn parse_null(&mut self) -> DoeResult<JsonValue> {
        self.expect_literal(b"null")?;
        Ok(JsonValue::Null)
    }

    fn parse_true(&mut self) -> DoeResult<JsonValue> {
        self.expect_literal(b"true")?;
        Ok(JsonValue::Bool(true))
    }

    fn parse_false(&mut self) -> DoeResult<JsonValue> {
        self.expect_literal(b"false")?;
        Ok(JsonValue::Bool(false))
    }

    fn parse_number(&mut self) -> DoeResult<JsonValue> {
        let start = self.pos;

        if self.peek() == Some(b'-') {
            self.pos += 1;
        }

        match self.peek() {
            Some(b'0') => {
                self.pos += 1;
                if matches!(self.peek(), Some(b'0'..=b'9')) {
                    return Err(self.err("Leading zeros are not allowed in JSON numbers"));
                }
            }
            Some(b'1'..=b'9') => {
                self.pos += 1;
                while matches!(self.peek(), Some(b'0'..=b'9')) {
                    self.pos += 1;
                }
            }
            _ => return Err(self.err("Invalid JSON number")),
        }

        if self.peek() == Some(b'.') {
            self.pos += 1;
            if !matches!(self.peek(), Some(b'0'..=b'9')) {
                return Err(self.err("Expected digit after decimal point"));
            }
            while matches!(self.peek(), Some(b'0'..=b'9')) {
                self.pos += 1;
            }
        }

        if matches!(self.peek(), Some(b'e' | b'E')) {
            self.pos += 1;
            if matches!(self.peek(), Some(b'+' | b'-')) {
                self.pos += 1;
            }
            if !matches!(self.peek(), Some(b'0'..=b'9')) {
                return Err(self.err("Expected digit in exponent"));
            }
            while matches!(self.peek(), Some(b'0'..=b'9')) {
                self.pos += 1;
            }
        }

        let slice = &self.src[start..self.pos];
        let val: f64 = slice
            .parse()
            .map_err(|_| self.err(format!("Invalid floating-point number '{}'", slice)))?;
        if !val.is_finite() {
            return Err(self.err(format!("JSON number out of finite f64 range: '{}'", slice)));
        }
        Ok(JsonValue::Number(val))
    }

    fn parse_hex4(&mut self) -> DoeResult<u16> {
        if self.pos + 4 > self.bytes.len() {
            return Err(self.err("Incomplete \\uXXXX escape sequence"));
        }
        let hex_bytes = &self.bytes[self.pos..self.pos + 4];
        if !hex_bytes.iter().all(|b| b.is_ascii_hexdigit()) {
            return Err(self.err("Invalid hex digits in \\uXXXX unicode escape"));
        }
        let hex_str = std::str::from_utf8(hex_bytes)
            .map_err(|_| self.err("Invalid hex digits in \\uXXXX unicode escape"))?;
        let val = u16::from_str_radix(hex_str, 16)
            .map_err(|_| self.err(format!("Invalid hex digits in unicode escape '\\u{}'", hex_str)))?;
        self.pos += 4;
        Ok(val)
    }

    fn parse_string(&mut self) -> DoeResult<String> {
        if self.peek() != Some(b'"') {
            return Err(self.err("Expected '\"'"));
        }
        self.pos += 1;
        let mut out = String::new();

        while self.pos < self.bytes.len() {
            let b = self.bytes[self.pos];
            match b {
                b'"' => {
                    self.pos += 1;
                    return Ok(out);
                }
                b'\\' => {
                    self.pos += 1;
                    let Some(esc) = self.peek() else {
                        return Err(self.err("Unterminated escape sequence in string"));
                    };
                    self.pos += 1;
                    match esc {
                        b'"' => out.push('"'),
                        b'\\' => out.push('\\'),
                        b'/' => out.push('/'),
                        b'b' => out.push('\u{0008}'),
                        b'f' => out.push('\u{000C}'),
                        b'n' => out.push('\n'),
                        b'r' => out.push('\r'),
                        b't' => out.push('\t'),
                        b'u' => {
                            let code = self.parse_hex4()?;
                            if (0xD800..=0xDBFF).contains(&code) {
                                // High surrogate: must be followed by \uXXXX low surrogate
                                if self.bytes.get(self.pos..self.pos + 2) != Some(b"\\u") {
                                    return Err(self.err("Unpaired high UTF-16 surrogate in string"));
                                }
                                self.pos += 2;
                                let low = self.parse_hex4()?;
                                if !(0xDC00..=0xDFFF).contains(&low) {
                                    return Err(self.err("Invalid low UTF-16 surrogate in string"));
                                }
                                let scalar = 0x10000
                                    + (((code as u32) - 0xD800) << 10)
                                    + ((low as u32) - 0xDC00);
                                let ch = char::from_u32(scalar)
                                    .ok_or_else(|| self.err("Invalid unicode scalar value"))?;
                                out.push(ch);
                            } else if (0xDC00..=0xDFFF).contains(&code) {
                                return Err(self.err("Unexpected lone low UTF-16 surrogate in string"));
                            } else {
                                let ch = char::from_u32(code as u32)
                                    .ok_or_else(|| self.err("Invalid unicode code point"))?;
                                out.push(ch);
                            }
                        }
                        _ => {
                            return Err(self.err(format!("Invalid escape sequence '\\{}'", esc as char)));
                        }
                    }
                }
                0x00..=0x1F => {
                    return Err(self.err("Unescaped control character in JSON string"));
                }
                _ => {
                    let ch = self.src[self.pos..]
                        .chars()
                        .next()
                        .ok_or_else(|| self.err("Invalid UTF-8 in string"))?;
                    out.push(ch);
                    self.pos += ch.len_utf8();
                }
            }
        }

        Err(self.err("Unterminated JSON string"))
    }

    fn parse_array(&mut self, depth: usize) -> DoeResult<JsonValue> {
        self.pos += 1; // consume '['
        self.skip_ws();
        let mut items = Vec::new();

        if self.peek() == Some(b']') {
            self.pos += 1;
            return Ok(JsonValue::Array(items));
        }

        loop {
            let val = self.parse_value(depth)?;
            items.push(val);
            self.skip_ws();
            match self.peek() {
                Some(b',') => {
                    self.pos += 1;
                    self.skip_ws();
                }
                Some(b']') => {
                    self.pos += 1;
                    return Ok(JsonValue::Array(items));
                }
                _ => return Err(self.err("Expected ',' or ']' in JSON array")),
            }
        }
    }

    fn parse_object(&mut self, depth: usize) -> DoeResult<JsonValue> {
        self.pos += 1; // consume '{'
        self.skip_ws();
        let mut entries = Vec::new();

        if self.peek() == Some(b'}') {
            self.pos += 1;
            return Ok(JsonValue::Object(entries));
        }

        loop {
            self.skip_ws();
            if self.peek() != Some(b'"') {
                return Err(self.err("Expected string key in JSON object"));
            }
            let key = self.parse_string()?;
            self.skip_ws();
            if self.peek() != Some(b':') {
                return Err(self.err("Expected ':' after object key"));
            }
            self.pos += 1;
            let val = self.parse_value(depth)?;
            entries.push((key, val));
            self.skip_ws();
            match self.peek() {
                Some(b',') => {
                    self.pos += 1;
                }
                Some(b'}') => {
                    self.pos += 1;
                    return Ok(JsonValue::Object(entries));
                }
                _ => return Err(self.err("Expected ',' or '}' in JSON object")),
            }
        }
    }
}

// ---------------------------------------------------------------------------
// .doex Project Serialization / Deserialization
// ---------------------------------------------------------------------------

/// Deserialized `.doex` project container holding format metadata, design table,
/// and optional saved analysis configurations.
#[derive(Debug, Clone, PartialEq)]
pub struct DoexProject {
    pub version: String,
    pub design: DesignTable,
    pub analyses: Vec<AnalysisConfig>,
}

impl DoexProject {
    pub fn new(design: DesignTable, analyses: Vec<AnalysisConfig>) -> Self {
        Self {
            version: DOEX_FORMAT_VERSION.to_string(),
            design,
            analyses,
        }
    }
}

fn require_field<'a>(obj: &'a JsonValue, key: &str, ctx: &str) -> DoeResult<&'a JsonValue> {
    obj.get(key)
        .ok_or_else(|| DoeError::ParseError(format!("Missing required field '{}' in {}", key, ctx)))
}

fn require_str<'a>(obj: &'a JsonValue, key: &str, ctx: &str) -> DoeResult<&'a str> {
    require_field(obj, key, ctx)?.as_str().ok_or_else(|| {
        DoeError::ParseError(format!("Field '{}' in {} must be a string", key, ctx))
    })
}

fn optional_str(obj: &JsonValue, key: &str, default: &str) -> DoeResult<String> {
    match obj.get(key) {
        None | Some(JsonValue::Null) => Ok(default.to_string()),
        Some(v) => v
            .as_str()
            .map(str::to_string)
            .ok_or_else(|| DoeError::ParseError(format!("Field '{}' must be a string", key))),
    }
}

fn require_f64(obj: &JsonValue, key: &str, ctx: &str) -> DoeResult<f64> {
    require_field(obj, key, ctx)?.as_f64().ok_or_else(|| {
        DoeError::ParseError(format!("Field '{}' in {} must be a finite number", key, ctx))
    })
}

fn optional_f64(obj: &JsonValue, key: &str, default: f64) -> DoeResult<f64> {
    match obj.get(key) {
        None | Some(JsonValue::Null) => Ok(default),
        Some(v) => v
            .as_f64()
            .ok_or_else(|| DoeError::ParseError(format!("Field '{}' must be a finite number", key))),
    }
}

fn require_usize(obj: &JsonValue, key: &str, ctx: &str) -> DoeResult<usize> {
    require_field(obj, key, ctx)?.as_usize().ok_or_else(|| {
        DoeError::ParseError(format!(
            "Field '{}' in {} must be a non-negative integer",
            key, ctx
        ))
    })
}

fn optional_bool(obj: &JsonValue, key: &str, default: bool) -> DoeResult<bool> {
    match obj.get(key) {
        None | Some(JsonValue::Null) => Ok(default),
        Some(v) => v
            .as_bool()
            .ok_or_else(|| DoeError::ParseError(format!("Field '{}' must be a boolean", key))),
    }
}

fn design_kind_from_str(s: &str) -> DoeResult<DesignKind> {
    match s {
        "TwoLevelFactorial" => Ok(DesignKind::TwoLevelFactorial),
        "FractionalFactorial" => Ok(DesignKind::FractionalFactorial),
        "PlackettBurman" => Ok(DesignKind::PlackettBurman),
        "GeneralFactorial" => Ok(DesignKind::GeneralFactorial),
        "CentralComposite" => Ok(DesignKind::CentralComposite),
        "BoxBehnken" => Ok(DesignKind::BoxBehnken),
        "HistoricalData" => Ok(DesignKind::HistoricalData),
        _ => Err(DoeError::ParseError(format!("Unknown DesignKind '{}'", s))),
    }
}

fn point_type_from_str(s: &str) -> DoeResult<PointType> {
    match s {
        "Factorial" => Ok(PointType::Factorial),
        "Axial" => Ok(PointType::Axial),
        "Center" => Ok(PointType::Center),
        "Vertex" => Ok(PointType::Vertex),
        "Edge" => Ok(PointType::Edge),
        "Custom" => Ok(PointType::Custom),
        _ => Err(DoeError::ParseError(format!("Unknown PointType '{}'", s))),
    }
}

fn ss_type_to_str(ss: SumOfSquaresType) -> &'static str {
    match ss {
        SumOfSquaresType::TypeI => "TypeI",
        SumOfSquaresType::TypeII => "TypeII",
        SumOfSquaresType::TypeIII => "TypeIII",
    }
}

fn ss_type_from_str(s: &str) -> DoeResult<SumOfSquaresType> {
    match s {
        "TypeI" => Ok(SumOfSquaresType::TypeI),
        "TypeII" => Ok(SumOfSquaresType::TypeII),
        "TypeIII" => Ok(SumOfSquaresType::TypeIII),
        _ => Err(DoeError::ParseError(format!("Unknown SumOfSquaresType '{}'", s))),
    }
}

fn factor_def_to_json(f: &FactorDef) -> JsonValue {
    let mut entries = vec![
        ("id".to_string(), JsonValue::from(f.id.as_str())),
        ("name".to_string(), JsonValue::from(f.name.as_str())),
        ("units".to_string(), JsonValue::from(f.units.as_str())),
    ];
    match &f.kind {
        FactorType::Numeric { low, high } => {
            entries.push(("type".to_string(), JsonValue::from("Numeric")));
            entries.push(("low".to_string(), JsonValue::from(*low)));
            entries.push(("high".to_string(), JsonValue::from(*high)));
        }
        FactorType::Categoric { levels } => {
            entries.push(("type".to_string(), JsonValue::from("Categoric")));
            entries.push((
                "levels".to_string(),
                JsonValue::Array(levels.iter().map(|l| JsonValue::from(l.as_str())).collect()),
            ));
        }
    }
    JsonValue::Object(entries)
}

fn factor_def_from_json(val: &JsonValue, idx: usize) -> DoeResult<FactorDef> {
    let ctx = format!("factors[{}]", idx);
    let id = require_str(val, "id", &ctx)?.to_string();
    let name = require_str(val, "name", &ctx)?.to_string();
    let units = optional_str(val, "units", "")?;
    let ftype = require_str(val, "type", &ctx)?;
    let kind = match ftype {
        "Numeric" => {
            let low = require_f64(val, "low", &ctx)?;
            let high = require_f64(val, "high", &ctx)?;
            FactorType::Numeric { low, high }
        }
        "Categoric" => {
            let arr = require_field(val, "levels", &ctx)?.as_array().ok_or_else(|| {
                DoeError::ParseError(format!("Field 'levels' in {} must be an array", ctx))
            })?;
            let mut levels = Vec::with_capacity(arr.len());
            for (li, lv) in arr.iter().enumerate() {
                let s = lv.as_str().ok_or_else(|| {
                    DoeError::ParseError(format!("{} levels[{}] must be a string", ctx, li))
                })?;
                levels.push(s.to_string());
            }
            if levels.is_empty() {
                return Err(DoeError::ParseError(format!(
                    "Categoric factor '{}' must have at least one level",
                    name
                )));
            }
            FactorType::Categoric { levels }
        }
        _ => {
            return Err(DoeError::ParseError(format!(
                "Unknown factor type '{}' in {}",
                ftype, ctx
            )));
        }
    };
    Ok(FactorDef {
        id,
        name,
        units,
        kind,
    })
}

fn response_def_to_json(r: &ResponseDef) -> JsonValue {
    JsonValue::Object(vec![
        ("id".to_string(), JsonValue::from(r.id.as_str())),
        ("name".to_string(), JsonValue::from(r.name.as_str())),
        ("units".to_string(), JsonValue::from(r.units.as_str())),
    ])
}

fn response_def_from_json(val: &JsonValue, idx: usize) -> DoeResult<ResponseDef> {
    let ctx = format!("responses[{}]", idx);
    let id = require_str(val, "id", &ctx)?.to_string();
    let name = require_str(val, "name", &ctx)?.to_string();
    let units = optional_str(val, "units", "")?;
    Ok(ResponseDef { id, name, units })
}

fn run_row_to_json(row: &RunRow) -> JsonValue {
    let factors = row
        .factors
        .iter()
        .map(|fv| match fv {
            FactorValue::Numeric(v) => JsonValue::from(*v),
            FactorValue::Categoric(s) => JsonValue::from(s.as_str()),
        })
        .collect();

    let responses = row
        .responses
        .iter()
        .map(|r| match r {
            Some(v) if v.is_finite() => JsonValue::Number(*v),
            _ => JsonValue::Null,
        })
        .collect();

    JsonValue::Object(vec![
        ("std_order".to_string(), JsonValue::from(row.std_order)),
        ("run_order".to_string(), JsonValue::from(row.run_order)),
        ("block".to_string(), JsonValue::from(row.block)),
        ("point_type".to_string(), JsonValue::from(row.point_type.as_str())),
        ("factors".to_string(), JsonValue::Array(factors)),
        ("responses".to_string(), JsonValue::Array(responses)),
        ("ignored".to_string(), JsonValue::Bool(row.ignored)),
        ("note".to_string(), JsonValue::from(row.note.as_str())),
    ])
}

fn run_row_from_json(
    val: &JsonValue,
    idx: usize,
    factor_defs: &[FactorDef],
    num_responses: usize,
) -> DoeResult<RunRow> {
    let ctx = format!("rows[{}]", idx);
    let std_order = require_usize(val, "std_order", &ctx)?;
    let run_order = require_usize(val, "run_order", &ctx)?;
    let block = match val.get("block") {
        None | Some(JsonValue::Null) => 1,
        Some(v) => v.as_usize().ok_or_else(|| {
            DoeError::ParseError(format!("Field 'block' in {} must be a non-negative integer", ctx))
        })?,
    };
    let point_type = match val.get("point_type") {
        None | Some(JsonValue::Null) => PointType::Custom,
        Some(v) => {
            let s = v.as_str().ok_or_else(|| {
                DoeError::ParseError(format!("Field 'point_type' in {} must be a string", ctx))
            })?;
            point_type_from_str(s)?
        }
    };

    let raw_factors = require_field(val, "factors", &ctx)?.as_array().ok_or_else(|| {
        DoeError::ParseError(format!("Field 'factors' in {} must be an array", ctx))
    })?;
    if raw_factors.len() != factor_defs.len() {
        return Err(DoeError::ParseError(format!(
            "{} has {} factor values, expected {}",
            ctx,
            raw_factors.len(),
            factor_defs.len()
        )));
    }
    let mut factors = Vec::with_capacity(factor_defs.len());
    for (fi, (fv_json, fdef)) in raw_factors.iter().zip(factor_defs.iter()).enumerate() {
        let fv = match &fdef.kind {
            FactorType::Numeric { .. } => {
                let n = fv_json.as_f64().ok_or_else(|| {
                    DoeError::ParseError(format!(
                        "{}.factors[{}] ('{}') must be a finite number",
                        ctx, fi, fdef.name
                    ))
                })?;
                FactorValue::Numeric(n)
            }
            FactorType::Categoric { .. } => {
                let s = fv_json.as_str().ok_or_else(|| {
                    DoeError::ParseError(format!(
                        "{}.factors[{}] ('{}') must be a string",
                        ctx, fi, fdef.name
                    ))
                })?;
                FactorValue::Categoric(s.to_string())
            }
        };
        factors.push(fv);
    }

    let raw_responses = match val.get("responses") {
        None | Some(JsonValue::Null) if num_responses == 0 => &[][..],
        Some(v) => v.as_array().ok_or_else(|| {
            DoeError::ParseError(format!("Field 'responses' in {} must be an array", ctx))
        })?,
        None => {
            return Err(DoeError::ParseError(format!(
                "Missing required field 'responses' in {}",
                ctx
            )));
        }
    };
    if raw_responses.len() != num_responses {
        return Err(DoeError::ParseError(format!(
            "{} has {} response values, expected {}",
            ctx,
            raw_responses.len(),
            num_responses
        )));
    }
    let mut responses = Vec::with_capacity(num_responses);
    for (ri, rv_json) in raw_responses.iter().enumerate() {
        match rv_json {
            JsonValue::Null => responses.push(None),
            JsonValue::Number(v) if v.is_finite() => responses.push(Some(*v)),
            _ => {
                return Err(DoeError::ParseError(format!(
                    "{}.responses[{}] must be a finite number or null",
                    ctx, ri
                )));
            }
        }
    }

    let ignored = optional_bool(val, "ignored", false)?;
    let note = optional_str(val, "note", "")?;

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

/// Convert a `DesignTable` to a `JsonValue`.
pub fn design_table_to_json(table: &DesignTable) -> JsonValue {
    JsonValue::Object(vec![
        ("name".to_string(), JsonValue::from(table.name.as_str())),
        ("kind".to_string(), JsonValue::from(table.kind.as_str())),
        (
            "factors".to_string(),
            JsonValue::Array(table.factors.iter().map(factor_def_to_json).collect()),
        ),
        (
            "responses".to_string(),
            JsonValue::Array(table.responses.iter().map(response_def_to_json).collect()),
        ),
        (
            "rows".to_string(),
            JsonValue::Array(table.rows.iter().map(run_row_to_json).collect()),
        ),
        ("notes".to_string(), JsonValue::from(table.notes.as_str())),
    ])
}

/// Reconstruct a `DesignTable` from a `JsonValue`.
pub fn design_table_from_json(val: &JsonValue) -> DoeResult<DesignTable> {
    let ctx = "DesignTable";
    if val.as_object().is_none() {
        return Err(DoeError::ParseError("DesignTable must be a JSON object".into()));
    }
    let name = require_str(val, "name", ctx)?.to_string();
    let kind = design_kind_from_str(require_str(val, "kind", ctx)?)?;

    let raw_factors = require_field(val, "factors", ctx)?.as_array().ok_or_else(|| {
        DoeError::ParseError("Field 'factors' in DesignTable must be an array".into())
    })?;
    let mut factors = Vec::with_capacity(raw_factors.len());
    for (i, fv) in raw_factors.iter().enumerate() {
        factors.push(factor_def_from_json(fv, i)?);
    }

    let raw_responses = match val.get("responses") {
        None | Some(JsonValue::Null) => &[][..],
        Some(v) => v.as_array().ok_or_else(|| {
            DoeError::ParseError("Field 'responses' in DesignTable must be an array".into())
        })?,
    };
    let mut responses = Vec::with_capacity(raw_responses.len());
    for (i, rv) in raw_responses.iter().enumerate() {
        responses.push(response_def_from_json(rv, i)?);
    }

    let raw_rows = require_field(val, "rows", ctx)?.as_array().ok_or_else(|| {
        DoeError::ParseError("Field 'rows' in DesignTable must be an array".into())
    })?;
    let mut rows = Vec::with_capacity(raw_rows.len());
    for (i, row_val) in raw_rows.iter().enumerate() {
        rows.push(run_row_from_json(row_val, i, &factors, responses.len())?);
    }

    let notes = optional_str(val, "notes", "")?;

    Ok(DesignTable {
        name,
        kind,
        factors,
        responses,
        rows,
        notes,
    })
}

/// Serialize a `TransformSpec` into a `JsonValue`.
pub fn transform_spec_to_json(spec: &TransformSpec) -> JsonValue {
    match *spec {
        TransformSpec::None => {
            JsonValue::Object(vec![("type".to_string(), JsonValue::from("None"))])
        }
        TransformSpec::Sqrt { k } => JsonValue::Object(vec![
            ("type".to_string(), JsonValue::from("Sqrt")),
            ("k".to_string(), JsonValue::from(k)),
        ]),
        TransformSpec::NaturalLog { k } => JsonValue::Object(vec![
            ("type".to_string(), JsonValue::from("NaturalLog")),
            ("k".to_string(), JsonValue::from(k)),
        ]),
        TransformSpec::Log10 { k } => JsonValue::Object(vec![
            ("type".to_string(), JsonValue::from("Log10")),
            ("k".to_string(), JsonValue::from(k)),
        ]),
        TransformSpec::InverseSqrt { k } => JsonValue::Object(vec![
            ("type".to_string(), JsonValue::from("InverseSqrt")),
            ("k".to_string(), JsonValue::from(k)),
        ]),
        TransformSpec::Inverse { k } => JsonValue::Object(vec![
            ("type".to_string(), JsonValue::from("Inverse")),
            ("k".to_string(), JsonValue::from(k)),
        ]),
        TransformSpec::Power { lambda, k } => JsonValue::Object(vec![
            ("type".to_string(), JsonValue::from("Power")),
            ("lambda".to_string(), JsonValue::from(lambda)),
            ("k".to_string(), JsonValue::from(k)),
        ]),
        TransformSpec::Logit { lower, upper } => JsonValue::Object(vec![
            ("type".to_string(), JsonValue::from("Logit")),
            ("lower".to_string(), JsonValue::from(lower)),
            ("upper".to_string(), JsonValue::from(upper)),
        ]),
        TransformSpec::ArcSinSqrt { k } => JsonValue::Object(vec![
            ("type".to_string(), JsonValue::from("ArcSinSqrt")),
            ("k".to_string(), JsonValue::from(k)),
        ]),
    }
}

/// Deserialize a `TransformSpec` from a `JsonValue`.
pub fn transform_spec_from_json(val: &JsonValue) -> DoeResult<TransformSpec> {
    let ctx = "TransformSpec";
    if let Some(s) = val.as_str() {
        if s == "None" {
            return Ok(TransformSpec::None);
        }
        return Err(DoeError::ParseError(format!(
            "TransformSpec string '{}' is unsupported; use object form",
            s
        )));
    }
    if val.as_object().is_none() {
        return Err(DoeError::ParseError(
            "TransformSpec must be a JSON object".into(),
        ));
    }
    let kind = require_str(val, "type", ctx)?;
    match kind {
        "None" => Ok(TransformSpec::None),
        "Sqrt" => Ok(TransformSpec::Sqrt {
            k: optional_f64(val, "k", 0.0)?,
        }),
        "NaturalLog" => Ok(TransformSpec::NaturalLog {
            k: optional_f64(val, "k", 0.0)?,
        }),
        "Log10" => Ok(TransformSpec::Log10 {
            k: optional_f64(val, "k", 0.0)?,
        }),
        "InverseSqrt" => Ok(TransformSpec::InverseSqrt {
            k: optional_f64(val, "k", 0.0)?,
        }),
        "Inverse" => Ok(TransformSpec::Inverse {
            k: optional_f64(val, "k", 0.0)?,
        }),
        "Power" => Ok(TransformSpec::Power {
            lambda: require_f64(val, "lambda", ctx)?,
            k: optional_f64(val, "k", 0.0)?,
        }),
        "Logit" => Ok(TransformSpec::Logit {
            lower: require_f64(val, "lower", ctx)?,
            upper: require_f64(val, "upper", ctx)?,
        }),
        "ArcSinSqrt" => Ok(TransformSpec::ArcSinSqrt {
            k: optional_f64(val, "k", 0.0)?,
        }),
        _ => Err(DoeError::ParseError(format!(
            "Unknown TransformSpec type '{}'",
            kind
        ))),
    }
}

fn model_term_to_json(term: &ModelTerm) -> JsonValue {
    JsonValue::Array(
        term.powers
            .iter()
            .map(|&(idx, exp)| {
                JsonValue::Array(vec![JsonValue::from(idx), JsonValue::from(exp as usize)])
            })
            .collect(),
    )
}

fn model_term_from_json(val: &JsonValue, term_idx: usize) -> DoeResult<ModelTerm> {
    let arr = val.as_array().ok_or_else(|| {
        DoeError::ParseError(format!("terms[{}] must be an array of [factor_idx, exp] pairs", term_idx))
    })?;
    let mut powers = Vec::with_capacity(arr.len());
    for (pi, pair_val) in arr.iter().enumerate() {
        let pair = pair_val.as_array().ok_or_else(|| {
            DoeError::ParseError(format!("terms[{}][{}] must be a 2-element array", term_idx, pi))
        })?;
        if pair.len() != 2 {
            return Err(DoeError::ParseError(format!(
                "terms[{}][{}] must have exactly 2 elements [factor_idx, exponent]",
                term_idx, pi
            )));
        }
        let factor_idx = pair[0].as_usize().ok_or_else(|| {
            DoeError::ParseError(format!(
                "terms[{}][{}][0] must be a non-negative integer factor index",
                term_idx, pi
            ))
        })?;
        let exp_u64 = pair[1].as_u64().ok_or_else(|| {
            DoeError::ParseError(format!(
                "terms[{}][{}][1] must be a non-negative integer exponent",
                term_idx, pi
            ))
        })?;
        let exp = u8::try_from(exp_u64).map_err(|_| {
            DoeError::ParseError(format!(
                "terms[{}][{}][1] exponent {} exceeds u8 range",
                term_idx, pi, exp_u64
            ))
        })?;
        powers.push((factor_idx, exp));
    }
    Ok(ModelTerm::new(powers))
}

/// Convert an `AnalysisConfig` to a `JsonValue`.
pub fn analysis_config_to_json(config: &AnalysisConfig) -> JsonValue {
    JsonValue::Object(vec![
        (
            "response_index".to_string(),
            JsonValue::from(config.response_index),
        ),
        (
            "transform".to_string(),
            transform_spec_to_json(&config.transform),
        ),
        (
            "terms".to_string(),
            JsonValue::Array(config.terms.iter().map(model_term_to_json).collect()),
        ),
        (
            "include_blocks".to_string(),
            JsonValue::Bool(config.include_blocks),
        ),
        (
            "include_curvature".to_string(),
            JsonValue::Bool(config.include_curvature),
        ),
        (
            "ss_type".to_string(),
            JsonValue::from(ss_type_to_str(config.ss_type)),
        ),
        ("alpha".to_string(), JsonValue::from(config.alpha)),
    ])
}

/// Reconstruct an `AnalysisConfig` from a `JsonValue`.
pub fn analysis_config_from_json(val: &JsonValue) -> DoeResult<AnalysisConfig> {
    let ctx = "AnalysisConfig";
    if val.as_object().is_none() {
        return Err(DoeError::ParseError(
            "AnalysisConfig must be a JSON object".into(),
        ));
    }
    let response_index = require_usize(val, "response_index", ctx)?;
    let transform = match val.get("transform") {
        None | Some(JsonValue::Null) => TransformSpec::None,
        Some(tv) => transform_spec_from_json(tv)?,
    };
    let raw_terms = require_field(val, "terms", ctx)?.as_array().ok_or_else(|| {
        DoeError::ParseError("Field 'terms' in AnalysisConfig must be an array".into())
    })?;
    let mut terms = Vec::with_capacity(raw_terms.len());
    for (i, tv) in raw_terms.iter().enumerate() {
        terms.push(model_term_from_json(tv, i)?);
    }
    let include_blocks = optional_bool(val, "include_blocks", true)?;
    let include_curvature = optional_bool(val, "include_curvature", false)?;
    let ss_type = match val.get("ss_type") {
        None | Some(JsonValue::Null) => SumOfSquaresType::TypeIII,
        Some(v) => {
            let s = v.as_str().ok_or_else(|| {
                DoeError::ParseError("Field 'ss_type' in AnalysisConfig must be a string".into())
            })?;
            ss_type_from_str(s)?
        }
    };
    let alpha = optional_f64(val, "alpha", 0.05)?;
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

/// Serialize a `.doex` project document containing format version `"1.0"`,
/// the `DesignTable`, and optional `AnalysisConfig` entries.
pub fn save_doex_string(table: &DesignTable, analyses: &[AnalysisConfig]) -> String {
    let root = JsonValue::Object(vec![
        ("format".to_string(), JsonValue::from("luminadoe")),
        ("version".to_string(), JsonValue::from(DOEX_FORMAT_VERSION)),
        ("design".to_string(), design_table_to_json(table)),
        (
            "analyses".to_string(),
            JsonValue::Array(analyses.iter().map(analysis_config_to_json).collect()),
        ),
    ]);
    to_json_pretty(&root)
}

/// Deserialize a `.doex` project JSON string into a `DoexProject`.
pub fn load_doex_string(input: &str) -> DoeResult<DoexProject> {
    let root = parse_json(input)?;
    if root.as_object().is_none() {
        return Err(DoeError::ParseError(
            "DOEX document root must be a JSON object".into(),
        ));
    }

    let version = match root.get("version").or_else(|| root.get("format_version")) {
        Some(v) => {
            let s = v.as_str().ok_or_else(|| {
                DoeError::ParseError("DOEX 'version' field must be a string".into())
            })?;
            let major = s.split('.').next().unwrap_or("");
            if major != "1" {
                return Err(DoeError::ParseError(format!(
                    "Unsupported DOEX format version '{}'",
                    s
                )));
            }
            s.to_string()
        }
        None => {
            return Err(DoeError::ParseError(
                "Missing required 'version' field in DOEX document".into(),
            ));
        }
    };

    let design_val = root.get("design").ok_or_else(|| {
        DoeError::ParseError("Missing required 'design' field in DOEX document".into())
    })?;
    let design = design_table_from_json(design_val)?;

    let analyses = match root.get("analyses") {
        None | Some(JsonValue::Null) => Vec::new(),
        Some(v) => {
            let arr = v.as_array().ok_or_else(|| {
                DoeError::ParseError("DOEX 'analyses' field must be an array".into())
            })?;
            let mut list = Vec::with_capacity(arr.len());
            for item in arr {
                list.push(analysis_config_from_json(item)?);
            }
            list
        }
    };

    Ok(DoexProject {
        version,
        design,
        analyses,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn json_roundtrip_primitives_and_escapes() {
        let val = JsonValue::Object(vec![
            ("null_val".into(), JsonValue::Null),
            ("nan_val".into(), JsonValue::Number(f64::NAN)),
            ("inf_val".into(), JsonValue::Number(f64::INFINITY)),
            ("neg_zero".into(), JsonValue::Number(-0.0)),
            ("bool_t".into(), JsonValue::Bool(true)),
            ("bool_f".into(), JsonValue::Bool(false)),
            ("num".into(), JsonValue::Number(-123.456e-2)),
            (
                "str".into(),
                JsonValue::String("line1\n\"quoted\"\\tab\t\u{0008}\u{000C}\u{0001}😀".into()),
            ),
            (
                "arr".into(),
                JsonValue::Array(vec![JsonValue::Number(1.0), JsonValue::Array(vec![])]),
            ),
            ("empty_obj".into(), JsonValue::Object(vec![])),
        ]);

        let compact = to_json_string(&val);
        let parsed = parse_json(&compact).expect("compact parse");
        assert!(parsed.get("nan_val").unwrap().is_null());
        assert!(parsed.get("inf_val").unwrap().is_null());
        assert_eq!(parsed.get("neg_zero").unwrap().as_f64(), Some(0.0));
        assert_eq!(parsed.get("bool_t").unwrap().as_bool(), Some(true));
        assert_eq!(parsed.get("bool_f").unwrap().as_bool(), Some(false));
        assert!((parsed.get("num").unwrap().as_f64().unwrap() - (-1.23456)).abs() < 1e-12);
        assert_eq!(
            parsed.get("str").unwrap().as_str(),
            Some("line1\n\"quoted\"\\tab\t\u{0008}\u{000C}\u{0001}😀")
        );

        let pretty = to_json_pretty(&val);
        let parsed_pretty = parse_json(&pretty).expect("pretty parse");
        assert_eq!(parsed, parsed_pretty);
    }

    #[test]
    fn json_parser_surrogate_pairs_and_errors() {
        let emoji = parse_json(r#""\uD83D\uDE00""#).unwrap();
        assert_eq!(emoji.as_str(), Some("😀"));

        let slash = parse_json(r#""a\/b""#).unwrap();
        assert_eq!(slash.as_str(), Some("a/b"));

        // Invalid cases
        assert!(parse_json("").is_err());
        assert!(parse_json("01").is_err());
        assert!(parse_json("1.").is_err());
        assert!(parse_json("1e+").is_err());
        assert!(parse_json("[1, 2,]").is_err());
        assert!(parse_json(r#"{"a": 1,}"#).is_err());
        assert!(parse_json(r#""\uD83D""#).is_err());
        assert!(parse_json(r#""\uDC00""#).is_err());
        assert!(parse_json("true false").is_err());
        assert!(parse_json("\"\n\"").is_err());
    }

    #[test]
    fn doex_roundtrip_full() {
        let table = DesignTable {
            name: "Chemical Process CCD".into(),
            kind: DesignKind::CentralComposite,
            factors: vec![
                FactorDef::numeric("A", "Time", "min", 80.0, 90.0),
                FactorDef::categoric(
                    "B",
                    "Catalyst",
                    "",
                    vec!["Alpha".into(), "Beta".into()],
                ),
            ],
            responses: vec![
                ResponseDef::new("R1", "Yield", "%"),
                ResponseDef::new("R2", "Viscosity", "cP"),
            ],
            rows: vec![
                RunRow {
                    std_order: 1,
                    run_order: 2,
                    block: 1,
                    point_type: PointType::Factorial,
                    factors: vec![
                        FactorValue::Numeric(80.0),
                        FactorValue::Categoric("Alpha".into()),
                    ],
                    responses: vec![Some(76.5), None],
                    ignored: false,
                    note: "baseline".into(),
                },
                RunRow {
                    std_order: 2,
                    run_order: 1,
                    block: 2,
                    point_type: PointType::Center,
                    factors: vec![
                        FactorValue::Numeric(85.0),
                        FactorValue::Categoric("Beta".into()),
                    ],
                    responses: vec![Some(81.2), Some(62.5)],
                    ignored: true,
                    note: "outlier".into(),
                },
            ],
            notes: "Pilot batch".into(),
        };

        let transforms = [
            TransformSpec::None,
            TransformSpec::Sqrt { k: 0.5 },
            TransformSpec::NaturalLog { k: 1.0 },
            TransformSpec::Log10 { k: 0.0 },
            TransformSpec::InverseSqrt { k: 2.0 },
            TransformSpec::Inverse { k: 0.0 },
            TransformSpec::Power { lambda: 0.3, k: 1.5 },
            TransformSpec::Logit {
                lower: 0.0,
                upper: 100.0,
            },
            TransformSpec::ArcSinSqrt { k: 0.0 },
        ];

        let analyses: Vec<AnalysisConfig> = transforms
            .iter()
            .enumerate()
            .map(|(i, &tr)| AnalysisConfig {
                response_index: i % 2,
                transform: tr,
                terms: vec![
                    ModelTerm::main(0),
                    ModelTerm::main(1),
                    ModelTerm::interaction2(0, 1),
                    ModelTerm::quadratic(0),
                ],
                include_blocks: i % 2 == 0,
                include_curvature: i % 2 == 1,
                ss_type: match i % 3 {
                    0 => SumOfSquaresType::TypeI,
                    1 => SumOfSquaresType::TypeII,
                    _ => SumOfSquaresType::TypeIII,
                },
                alpha: 0.05,
            })
            .collect();

        let serialized = save_doex_string(&table, &analyses);
        let loaded = load_doex_string(&serialized).expect("load .doex");
        assert_eq!(loaded.version, "1.0");
        assert_eq!(loaded.design, table);
        assert_eq!(loaded.analyses, analyses);
    }

    #[test]
    fn doex_optional_analyses_omitted() {
        let table = DesignTable {
            name: "Minimal".into(),
            kind: DesignKind::HistoricalData,
            factors: vec![FactorDef::numeric("A", "X", "", 0.0, 1.0)],
            responses: vec![],
            rows: vec![RunRow {
                std_order: 1,
                run_order: 1,
                block: 1,
                point_type: PointType::Custom,
                factors: vec![FactorValue::Numeric(0.5)],
                responses: vec![],
                ignored: false,
                note: String::new(),
            }],
            notes: String::new(),
        };
        let raw = JsonValue::Object(vec![
            ("version".into(), JsonValue::from("1.0")),
            ("design".into(), design_table_to_json(&table)),
        ])
        .to_json_string();
        let loaded = load_doex_string(&raw).expect("load without analyses");
        assert!(loaded.analyses.is_empty());
        assert_eq!(loaded.design, table);
    }

    #[test]
    fn json_edge_cases_utf8_depth_and_doex_errors() {
        // Malformed \u escape landing inside multi-byte UTF-8 must error, never panic
        assert!(parse_json("\"\\u1😀\"").is_err());
        assert!(parse_json("1e1000").is_err());

        // Deep nesting beyond limit returns ParseError cleanly
        let deep = format!("{}{}", "[".repeat(300), "]".repeat(300));
        assert!(matches!(parse_json(&deep), Err(DoeError::ParseError(_))));

        // Unsupported .doex major version
        let bad_ver = r#"{"version": "2.0", "design": {}}"#;
        assert!(matches!(load_doex_string(bad_ver), Err(DoeError::ParseError(_))));

        // Missing design field
        let no_design = r#"{"version": "1.0"}"#;
        assert!(matches!(load_doex_string(no_design), Err(DoeError::ParseError(_))));
    }
}

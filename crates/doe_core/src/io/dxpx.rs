use crate::error::{DoeError, DoeResult};
use crate::types::{
    factor_symbol, DesignKind, DesignTable, FactorDef, FactorType, FactorValue, PointType,
    ResponseDef, RunRow,
};

const MAX_XML_DEPTH: usize = 256;

/// Lightweight XML DOM element produced by [`parse_xml`].
#[derive(Debug, Clone, PartialEq)]
pub struct XmlElement {
    pub tag: String,
    pub attributes: Vec<(String, String)>,
    pub children: Vec<XmlElement>,
    pub text: String,
}

impl XmlElement {
    /// Local tag name with any XML namespace prefix stripped (e.g. `dx:Design` -> `Design`).
    pub fn local_name(&self) -> &str {
        local_name_of(&self.tag)
    }

    pub fn tag_eq_ci(&self, name: &str) -> bool {
        self.local_name().eq_ignore_ascii_case(name)
    }

    pub fn attr(&self, name: &str) -> Option<&str> {
        self.attributes
            .iter()
            .find(|(k, _)| k == name)
            .map(|(_, v)| v.as_str())
    }

    pub fn attr_ci(&self, name: &str) -> Option<&str> {
        self.attributes
            .iter()
            .find(|(k, _)| local_name_of(k).eq_ignore_ascii_case(name))
            .map(|(_, v)| v.as_str())
    }

    pub fn child_ci(&self, tag: &str) -> Option<&XmlElement> {
        self.children.iter().find(|c| c.tag_eq_ci(tag))
    }

    pub fn children_ci<'a>(&'a self, tag: &'a str) -> Vec<&'a XmlElement> {
        self.children.iter().filter(|c| c.tag_eq_ci(tag)).collect()
    }

    pub fn text_trimmed(&self) -> &str {
        self.text.trim()
    }

    /// Depth-first search for the first descendant element matching `tag` (case-insensitive).
    pub fn find_descendant_ci(&self, tag: &str) -> Option<&XmlElement> {
        for child in &self.children {
            if child.tag_eq_ci(tag) {
                return Some(child);
            }
            if let Some(found) = child.find_descendant_ci(tag) {
                return Some(found);
            }
        }
        None
    }

    /// Look up a scalar field from attributes first, then from leaf child elements.
    fn field_ci<'a>(&'a self, names: &[&str]) -> Option<&'a str> {
        for &name in names {
            if let Some(v) = self.attr_ci(name) {
                return Some(v.trim());
            }
        }
        for &name in names {
            if let Some(child) = self.child_ci(name) {
                if child.children.is_empty() {
                    let t = child.text_trimmed();
                    if !t.is_empty() {
                        return Some(t);
                    }
                    if let Some(v) = child.attr_ci("value") {
                        return Some(v.trim());
                    }
                    return Some("");
                }
            }
        }
        None
    }
}

fn local_name_of(name: &str) -> &str {
    match name.rsplit_once(':') {
        Some((_, local)) => local,
        None => name,
    }
}

// ---------------------------------------------------------------------------
// Pure-Rust Lightweight XML Parser
// ---------------------------------------------------------------------------

/// Parse an XML document string into a root [`XmlElement`].
///
/// Supports XML declarations (`<?xml ...?>`), processing instructions, comments,
/// `<!DOCTYPE ...>`, `<![CDATA[...]]>`, self-closing tags, single/double-quoted attributes,
/// and standard + numeric XML entity references. Returns `DoeError::ParseError` on
/// malformed or unbalanced XML.
pub fn parse_xml(xml: &str) -> DoeResult<XmlElement> {
    let trimmed = xml.strip_prefix('\u{FEFF}').unwrap_or(xml);
    let mut parser = XmlParser::new(trimmed);
    parser.skip_prolog()?;
    if parser.is_eof() {
        return Err(DoeError::ParseError(
            "XML document is empty or has no root element".to_string(),
        ));
    }
    if !parser.starts_with("<") || parser.starts_with("</") {
        return Err(parser.err("Expected XML root opening tag"));
    }
    let root = parser.parse_element(0)?;
    parser.skip_misc()?;
    if !parser.is_eof() {
        return Err(parser.err("Unexpected trailing content after XML root element"));
    }
    Ok(root)
}

struct XmlParser<'a> {
    src: &'a str,
    bytes: &'a [u8],
    pos: usize,
}

impl<'a> XmlParser<'a> {
    fn new(src: &'a str) -> Self {
        Self {
            src,
            bytes: src.as_bytes(),
            pos: 0,
        }
    }

    fn is_eof(&self) -> bool {
        self.pos >= self.bytes.len()
    }

    fn remaining(&self) -> &'a str {
        &self.src[self.pos..]
    }

    fn starts_with(&self, pat: &str) -> bool {
        self.remaining().starts_with(pat)
    }

    fn peek(&self) -> Option<u8> {
        self.bytes.get(self.pos).copied()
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

    fn err(&self, msg: impl Into<String>) -> DoeError {
        let (line, col) = self.line_col();
        DoeError::ParseError(format!(
            "XML error at line {}, column {}: {}",
            line,
            col,
            msg.into()
        ))
    }

    fn skip_ws(&mut self) {
        while let Some(b) = self.peek() {
            match b {
                b' ' | b'\t' | b'\n' | b'\r' => self.pos += 1,
                _ => break,
            }
        }
    }

    fn skip_comment(&mut self) -> DoeResult<()> {
        self.pos += 4; // consume "<!--"
        if let Some(rel) = self.remaining().find("-->") {
            self.pos += rel + 3;
            Ok(())
        } else {
            Err(self.err("Unterminated XML comment"))
        }
    }

    fn skip_pi(&mut self) -> DoeResult<()> {
        self.pos += 2; // consume "<?"
        if let Some(rel) = self.remaining().find("?>") {
            self.pos += rel + 2;
            Ok(())
        } else {
            Err(self.err("Unterminated XML processing instruction"))
        }
    }

    fn skip_doctype(&mut self) -> DoeResult<()> {
        self.pos += 9; // consume "<!DOCTYPE"
        let mut bracket_depth: usize = 0;
        let mut quote: Option<u8> = None;

        while self.pos < self.bytes.len() {
            let b = self.bytes[self.pos];
            self.pos += 1;
            if let Some(q) = quote {
                if b == q {
                    quote = None;
                }
                continue;
            }
            match b {
                b'"' | b'\'' => quote = Some(b),
                b'[' => bracket_depth += 1,
                b']' => bracket_depth = bracket_depth.saturating_sub(1),
                b'>' if bracket_depth == 0 => return Ok(()),
                _ => {}
            }
        }
        Err(self.err("Unterminated <!DOCTYPE declaration"))
    }

    fn skip_prolog(&mut self) -> DoeResult<()> {
        loop {
            self.skip_ws();
            if self.starts_with("<?") {
                self.skip_pi()?;
            } else if self.starts_with("<!--") {
                self.skip_comment()?;
            } else if self
                .bytes
                .get(self.pos..self.pos + 9)
                .map(|s| s.eq_ignore_ascii_case(b"<!DOCTYPE"))
                .unwrap_or(false)
            {
                self.skip_doctype()?;
            } else {
                break;
            }
        }
        Ok(())
    }

    fn skip_misc(&mut self) -> DoeResult<()> {
        loop {
            self.skip_ws();
            if self.starts_with("<?") {
                self.skip_pi()?;
            } else if self.starts_with("<!--") {
                self.skip_comment()?;
            } else {
                break;
            }
        }
        Ok(())
    }

    fn parse_name(&mut self) -> DoeResult<String> {
        let start = self.pos;
        let mut chars = self.remaining().chars();
        let Some(first) = chars.next() else {
            return Err(self.err("Unexpected end of input while reading XML name"));
        };
        if !(first.is_alphabetic() || first == '_' || first == ':') {
            return Err(self.err(format!("Invalid XML name start character '{}'", first)));
        }
        self.pos += first.len_utf8();
        for ch in chars {
            if ch.is_alphanumeric() || ch == '_' || ch == '-' || ch == '.' || ch == ':' {
                self.pos += ch.len_utf8();
            } else {
                break;
            }
        }
        Ok(self.src[start..self.pos].to_string())
    }

    fn parse_attr_value(&mut self) -> DoeResult<String> {
        let Some(quote) = self.peek() else {
            return Err(self.err("Expected attribute quote"));
        };
        if quote != b'"' && quote != b'\'' {
            return Err(self.err("Attribute value must be enclosed in single or double quotes"));
        }
        self.pos += 1;
        let start = self.pos;
        while self.pos < self.bytes.len() {
            let b = self.bytes[self.pos];
            if b == quote {
                let raw = &self.src[start..self.pos];
                self.pos += 1;
                return decode_xml_entities(raw).map_err(|msg| self.err(msg));
            }
            if b == b'<' {
                return Err(self.err("Unescaped '<' is not allowed inside an XML attribute value"));
            }
            self.pos += 1;
        }
        Err(self.err("Unterminated XML attribute value"))
    }

    fn parse_element(&mut self, depth: usize) -> DoeResult<XmlElement> {
        if depth > MAX_XML_DEPTH {
            return Err(self.err("Maximum XML nesting depth exceeded"));
        }
        if self.peek() != Some(b'<') {
            return Err(self.err("Expected '<' at start of XML element"));
        }
        self.pos += 1;

        let tag = self.parse_name()?;
        let mut attributes = Vec::new();
        let self_closing: bool;

        loop {
            let before_ws = self.pos;
            self.skip_ws();
            let had_ws = self.pos > before_ws;

            if self.starts_with("/>") {
                self.pos += 2;
                self_closing = true;
                break;
            }
            if self.peek() == Some(b'>') {
                self.pos += 1;
                self_closing = false;
                break;
            }
            if self.is_eof() {
                return Err(self.err(format!("Unterminated opening tag <{}>", tag)));
            }
            if !had_ws {
                return Err(self.err(format!(
                    "Expected whitespace or '>' in opening tag <{}>",
                    tag
                )));
            }

            let attr_name = self.parse_name()?;
            self.skip_ws();
            if self.peek() != Some(b'=') {
                return Err(self.err(format!(
                    "Expected '=' after attribute '{}' in <{}>",
                    attr_name, tag
                )));
            }
            self.pos += 1;
            self.skip_ws();
            let attr_val = self.parse_attr_value()?;
            attributes.push((attr_name, attr_val));
        }

        if self_closing {
            return Ok(XmlElement {
                tag,
                attributes,
                children: Vec::new(),
                text: String::new(),
            });
        }

        let mut children = Vec::new();
        let mut text = String::new();

        loop {
            if self.is_eof() {
                return Err(self.err(format!("Unclosed XML element <{}>", tag)));
            }

            // Read character data up to the next '<'
            let text_start = self.pos;
            while self.pos < self.bytes.len() && self.bytes[self.pos] != b'<' {
                self.pos += 1;
            }
            if self.pos > text_start {
                let raw_text = &self.src[text_start..self.pos];
                let decoded = decode_xml_entities(raw_text).map_err(|msg| self.err(msg))?;
                text.push_str(&decoded);
            }

            if self.is_eof() {
                return Err(self.err(format!("Unclosed XML element <{}>", tag)));
            }

            if self.starts_with("<!--") {
                self.skip_comment()?;
            } else if self.starts_with("<![CDATA[") {
                self.pos += 9;
                if let Some(rel) = self.remaining().find("]]>") {
                    text.push_str(&self.remaining()[..rel]);
                    self.pos += rel + 3;
                } else {
                    return Err(self.err("Unterminated <![CDATA[ section"));
                }
            } else if self.starts_with("<?") {
                self.skip_pi()?;
            } else if self.starts_with("</") {
                self.pos += 2;
                let close_tag = self.parse_name()?;
                self.skip_ws();
                if self.peek() != Some(b'>') {
                    return Err(self.err(format!("Expected '>' in closing tag </{}>", close_tag)));
                }
                self.pos += 1;
                if close_tag != tag {
                    return Err(self.err(format!(
                        "Mismatched closing tag </{}> for opening tag <{}>",
                        close_tag, tag
                    )));
                }
                return Ok(XmlElement {
                    tag,
                    attributes,
                    children,
                    text,
                });
            } else {
                let child = self.parse_element(depth + 1)?;
                children.push(child);
            }
        }
    }
}

fn decode_xml_entities(input: &str) -> Result<String, String> {
    if !input.contains('&') {
        return Ok(input.to_string());
    }
    let mut out = String::with_capacity(input.len());
    let mut rest = input;
    while let Some(amp_idx) = rest.find('&') {
        out.push_str(&rest[..amp_idx]);
        let after_amp = &rest[amp_idx + 1..];
        let Some(semi_idx) = after_amp.find(';') else {
            return Err("Unterminated XML entity reference (missing ';')".to_string());
        };
        let entity = &after_amp[..semi_idx];
        if entity.is_empty() || entity.contains('&') || entity.contains('<') {
            return Err(format!("Malformed XML entity reference '&{};'", entity));
        }

        if let Some(num_str) = entity.strip_prefix('#') {
            let code = if let Some(hex) = num_str
                .strip_prefix('x')
                .or_else(|| num_str.strip_prefix('X'))
            {
                u32::from_str_radix(hex, 16)
                    .map_err(|_| format!("Invalid hex character reference '&#{};'", num_str))?
            } else {
                num_str
                    .parse::<u32>()
                    .map_err(|_| format!("Invalid decimal character reference '&#{};'", num_str))?
            };
            if code == 0 {
                return Err("Null character reference '&#0;' is not valid in XML".to_string());
            }
            let ch = char::from_u32(code)
                .ok_or_else(|| format!("Invalid unicode scalar value in '&#{};'", num_str))?;
            out.push(ch);
        } else {
            match entity {
                "amp" => out.push('&'),
                "lt" => out.push('<'),
                "gt" => out.push('>'),
                "quot" => out.push('"'),
                "apos" => out.push('\''),
                "nbsp" => out.push(' '),
                "deg" => out.push('°'),
                "mu" => out.push('μ'),
                "plusmn" => out.push('±'),
                "times" => out.push('×'),
                "minus" => out.push('−'),
                _ => return Err(format!("Unknown XML entity reference '&{};'", entity)),
            }
        }

        rest = &after_amp[semi_idx + 1..];
    }
    out.push_str(rest);
    Ok(out)
}

// ---------------------------------------------------------------------------
// Stat-Ease Design-Expert (.dxpx) Importer
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ParsedFactorKindHint {
    Numeric,
    Categoric,
    Unknown,
}

struct ParsedFactorDraft {
    id: String,
    xml_id: Option<String>,
    name: String,
    units: String,
    hint: ParsedFactorKindHint,
    explicit_bounds: Option<(f64, f64)>,
    levels: Vec<String>,
}

struct ParsedResponseDraft {
    def: ResponseDef,
    xml_id: Option<String>,
}

const ROW_METADATA_KEYS: &[&str] = &[
    "std",
    "stdorder",
    "std_order",
    "standard",
    "standardorder",
    "standard_order",
    "stdid",
    "run",
    "runorder",
    "run_order",
    "runnumber",
    "run_number",
    "order",
    "block",
    "blockid",
    "block_id",
    "blk",
    "blocknumber",
    "pointtype",
    "point_type",
    "spacetype",
    "space_type",
    "buildtype",
    "type",
    "ignored",
    "ignore",
    "excluded",
    "exclude",
    "isignored",
    "status",
    "state",
    "rowstatus",
    "note",
    "notes",
    "comment",
    "comments",
    "memo",
];

fn is_row_metadata_key(key: &str) -> bool {
    let lower = key.trim().to_ascii_lowercase();
    ROW_METADATA_KEYS.iter().any(|&k| k == lower)
}

const RUN_CONTAINER_TAGS: &[&str] = &[
    "Runs",
    "DesignData",
    "Data",
    "Rows",
    "RunTable",
    "DesignMatrix",
    "DesignRuns",
    "Table",
];

const FACTOR_CONTAINER_TAGS: &[&str] = &["Factors", "FactorList", "Inputs", "DesignFactors"];
const FACTOR_ITEM_TAGS: &[&str] = &[
    "Factor",
    "NumericFactor",
    "CategoricFactor",
    "CategoricalFactor",
    "Component",
    "Input",
];

const RESPONSE_CONTAINER_TAGS: &[&str] = &["Responses", "ResponseList", "Outputs", "DesignResponses"];
const RESPONSE_ITEM_TAGS: &[&str] = &["Response", "Output"];

const ROW_ITEM_TAGS: &[&str] = &["Run", "Row", "Record", "Point", "DesignRow"];

fn is_tag_in(el: &XmlElement, list: &[&str]) -> bool {
    list.iter().any(|&t| el.tag_eq_ci(t))
}

fn find_section_outside_runs<'a>(
    scope: &'a XmlElement,
    container_tags: &[&str],
) -> Option<&'a XmlElement> {
    // Prefer direct child match first.
    for child in &scope.children {
        if is_tag_in(child, container_tags) {
            return Some(child);
        }
    }
    // Descend into non-run-data containers (e.g., <DesignInfo>, <Study>, <Header>).
    for child in &scope.children {
        if is_tag_in(child, RUN_CONTAINER_TAGS) {
            continue;
        }
        if let Some(found) = find_section_outside_runs(child, container_tags) {
            return Some(found);
        }
    }
    None
}

fn find_runs_container<'a>(scope: &'a XmlElement) -> Option<&'a XmlElement> {
    for &tag in RUN_CONTAINER_TAGS {
        if let Some(child) = scope.child_ci(tag) {
            if child.children.iter().any(|c| is_tag_in(c, ROW_ITEM_TAGS)) {
                return Some(child);
            }
        }
    }
    for &tag in RUN_CONTAINER_TAGS {
        if let Some(desc) = scope.find_descendant_ci(tag) {
            if desc.children.iter().any(|c| is_tag_in(c, ROW_ITEM_TAGS)) {
                return Some(desc);
            }
        }
    }
    None
}

fn parse_design_kind(raw: &str) -> Option<DesignKind> {
    let lower = raw.trim().to_ascii_lowercase();
    if lower.is_empty() {
        return None;
    }
    if lower.contains("central composite")
        || lower.contains("centralcomposite")
        || lower == "ccd"
        || lower.contains(" ccd")
    {
        Some(DesignKind::CentralComposite)
    } else if lower.contains("box-behnken")
        || lower.contains("box behnken")
        || lower.contains("boxbehnken")
        || lower == "bbd"
    {
        Some(DesignKind::BoxBehnken)
    } else if lower.contains("definitive")
        || lower.contains("definitivescreening")
        || lower == "dsd"
        || lower.contains(" dsd")
    {
        Some(DesignKind::DefinitiveScreening)
    } else if lower.contains("d-optimal")
        || lower.contains("doptimal")
        || lower.contains("d optimal")
        || lower.contains("optimal")
    {
        Some(DesignKind::DOptimal)
    } else if lower.contains("plackett") || lower.contains("burman") {
        Some(DesignKind::PlackettBurman)
    } else if lower.contains("fractional") {
        Some(DesignKind::FractionalFactorial)
    } else if lower.contains("general factorial")
        || lower.contains("generalfactorial")
        || lower.contains("multilevel")
        || lower.contains("randomized subtype")
    {
        Some(DesignKind::GeneralFactorial)
    } else if lower.contains("two-level")
        || lower.contains("two level")
        || lower.contains("twolevelfactorial")
        || lower.contains("2-level")
        || lower.contains("2^")
        || lower.contains("factorial")
    {
        Some(DesignKind::TwoLevelFactorial)
    } else if lower.contains("historical")
        || lower.contains("custom")
        || lower.contains("user-defined")
    {
        Some(DesignKind::HistoricalData)
    } else {
        None
    }
}

fn parse_point_type(raw: &str) -> Option<PointType> {
    let lower = raw.trim().to_ascii_lowercase();
    if lower.is_empty() {
        return None;
    }
    if lower.contains("axial") || lower.contains("star") {
        Some(PointType::Axial)
    } else if lower.contains("center") || lower.contains("centre") {
        Some(PointType::Center)
    } else if lower.contains("factorial") || lower == "fact" || lower == "cube" {
        Some(PointType::Factorial)
    } else if lower.contains("vertex") || lower.contains("vertices") {
        Some(PointType::Vertex)
    } else if lower.contains("edge") {
        Some(PointType::Edge)
    } else if lower.contains("custom") || lower.contains("model") || lower.contains("replicate") {
        Some(PointType::Custom)
    } else {
        None
    }
}

fn parse_factor_draft(fel: &XmlElement, idx: usize) -> DoeResult<ParsedFactorDraft> {
    let xml_id = fel
        .field_ci(&["id", "colId"])
        .filter(|s| !s.is_empty())
        .map(str::to_string);

    let id = fel
        .field_ci(&["symbol", "code", "letter", "alias"])
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .or_else(|| {
            xml_id
                .as_deref()
                .filter(|s| !s.chars().all(|c| c.is_ascii_digit()))
                .map(str::to_string)
        })
        .unwrap_or_else(|| factor_symbol(idx));

    let name = fel
        .field_ci(&["name", "label", "title"])
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .unwrap_or_else(|| id.clone());

    let units = fel
        .field_ci(&["units", "unit"])
        .unwrap_or("")
        .to_string();

    let mut hint = if fel.tag_eq_ci("CategoricFactor") || fel.tag_eq_ci("CategoricalFactor") {
        ParsedFactorKindHint::Categoric
    } else if fel.tag_eq_ci("NumericFactor") {
        ParsedFactorKindHint::Numeric
    } else {
        ParsedFactorKindHint::Unknown
    };

    if let Some(type_str) = fel.field_ci(&[
        "type",
        "kind",
        "factorType",
        "dataType",
        "subtype",
        "category",
    ]) {
        let lower = type_str.to_ascii_lowercase();
        if lower.contains("categor")
            || lower.contains("nominal")
            || lower.contains("ordinal")
            || lower == "text"
            || lower == "string"
        {
            hint = ParsedFactorKindHint::Categoric;
        } else if lower.contains("numer")
            || lower.contains("contin")
            || lower == "real"
            || lower == "float"
            || lower == "number"
            || lower == "integer"
        {
            hint = ParsedFactorKindHint::Numeric;
        }
    }

    // Collect explicit numeric low/high bounds from attributes, child tags, or <Range>/<Limits>.
    let low_str = fel
        .field_ci(&[
            "low",
            "lowActual",
            "low_actual",
            "min",
            "lower",
            "lowLevel",
            "low_level",
            "minusOne",
            "lowValue",
        ])
        .or_else(|| {
            fel.child_ci("Range")
                .or_else(|| fel.child_ci("Limits"))
                .and_then(|r| r.field_ci(&["low", "min", "lower"]))
        });

    let high_str = fel
        .field_ci(&[
            "high",
            "highActual",
            "high_actual",
            "max",
            "upper",
            "highLevel",
            "high_level",
            "plusOne",
            "highValue",
        ])
        .or_else(|| {
            fel.child_ci("Range")
                .or_else(|| fel.child_ci("Limits"))
                .and_then(|r| r.field_ci(&["high", "max", "upper"]))
        });

    let mut explicit_bounds = match (low_str, high_str) {
        (Some(ls), Some(hs)) if !ls.is_empty() && !hs.is_empty() => {
            let low = ls.parse::<f64>().map_err(|_| {
                DoeError::ParseError(format!(
                    "Invalid numeric low bound '{}' for factor '{}'",
                    ls, name
                ))
            })?;
            let high = hs.parse::<f64>().map_err(|_| {
                DoeError::ParseError(format!(
                    "Invalid numeric high bound '{}' for factor '{}'",
                    hs, name
                ))
            })?;
            if !low.is_finite() || !high.is_finite() {
                return Err(DoeError::ParseError(format!(
                    "Non-finite bounds for factor '{}'",
                    name
                )));
            }
            Some((low, high))
        }
        _ => None,
    };

    // Collect <Level> elements from <Levels> wrapper, direct <Level> children, or `levels` attr.
    let mut levels: Vec<String> = Vec::new();
    fn push_level(levels: &mut Vec<String>, s: &str) {
        let t = s.trim();
        if !t.is_empty() && !levels.iter().any(|existing| existing == t) {
            levels.push(t.to_string());
        }
    }

    if let Some(levels_el) = fel.child_ci("Levels").or_else(|| fel.child_ci("Categories")) {
        for lvl in &levels_el.children {
            if lvl.tag_eq_ci("Level") || lvl.tag_eq_ci("Category") || lvl.tag_eq_ci("Item") {
                let val = if !lvl.text_trimmed().is_empty() {
                    lvl.text_trimmed()
                } else {
                    lvl.attr_ci("value")
                        .or_else(|| lvl.attr_ci("name"))
                        .or_else(|| lvl.attr_ci("label"))
                        .unwrap_or("")
                };
                push_level(&mut levels, val);
            }
        }
        if levels.is_empty() && !levels_el.text_trimmed().is_empty() {
            for part in levels_el.text_trimmed().split(',') {
                push_level(&mut levels, part);
            }
        }
    }

    for lvl in fel.children_ci("Level") {
        let val = if !lvl.text_trimmed().is_empty() {
            lvl.text_trimmed()
        } else {
            lvl.attr_ci("value")
                .or_else(|| lvl.attr_ci("name"))
                .or_else(|| lvl.attr_ci("label"))
                .unwrap_or("")
        };
        push_level(&mut levels, val);
    }

    if levels.is_empty() {
        if let Some(attr_lvls) = fel.attr_ci("levels") {
            for part in attr_lvls.split(',') {
                push_level(&mut levels, part);
            }
        }
    }

    // Refine hint & bounds using parsed low/high and levels.
    if hint == ParsedFactorKindHint::Unknown {
        if explicit_bounds.is_some() {
            hint = ParsedFactorKindHint::Numeric;
        } else if !levels.is_empty() {
            let all_nums = levels
                .iter()
                .all(|l| l.parse::<f64>().map(|v| v.is_finite()).unwrap_or(false));
            hint = if all_nums {
                ParsedFactorKindHint::Numeric
            } else {
                ParsedFactorKindHint::Categoric
            };
        }
    }

    if hint == ParsedFactorKindHint::Numeric && explicit_bounds.is_none() && !levels.is_empty() {
        let mut nums = Vec::new();
        for l in &levels {
            if let Ok(v) = l.parse::<f64>() {
                if v.is_finite() {
                    nums.push(v);
                }
            }
        }
        if !nums.is_empty() {
            let low = nums.iter().copied().fold(f64::INFINITY, f64::min);
            let high = nums.iter().copied().fold(f64::NEG_INFINITY, f64::max);
            explicit_bounds = Some((low, high));
        }
    }

    Ok(ParsedFactorDraft {
        id,
        xml_id,
        name,
        units,
        hint,
        explicit_bounds,
        levels,
    })
}

fn parse_response_draft(rel: &XmlElement, idx: usize) -> ParsedResponseDraft {
    let xml_id = rel
        .field_ci(&["id", "colId"])
        .filter(|s| !s.is_empty())
        .map(str::to_string);

    let id = rel
        .field_ci(&["symbol", "code"])
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .or_else(|| {
            xml_id
                .as_deref()
                .filter(|s| !s.chars().all(|c| c.is_ascii_digit()))
                .map(str::to_string)
        })
        .unwrap_or_else(|| format!("R{}", idx + 1));

    let name = rel
        .field_ci(&["name", "label", "title"])
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .unwrap_or_else(|| id.clone());

    let units = rel
        .field_ci(&["units", "unit"])
        .unwrap_or("")
        .to_string();

    ParsedResponseDraft {
        def: ResponseDef { id, name, units },
        xml_id,
    }
}

fn parse_block_number(raw: &str, block_names: &mut Vec<String>) -> usize {
    let t = raw.trim();
    if t.is_empty() {
        return 1;
    }
    if let Ok(n) = t.parse::<usize>() {
        return n.max(1);
    }
    // Handle Design-Expert style "Block 1", "Block 2", "Blk 3"
    if let Some(last_tok) = t.split_whitespace().last() {
        if let Ok(n) = last_tok.parse::<usize>() {
            return n.max(1);
        }
    }
    if let Some(pos) = block_names.iter().position(|b| b.eq_ignore_ascii_case(t)) {
        pos + 1
    } else {
        block_names.push(t.to_string());
        block_names.len()
    }
}

fn parse_ignored_str(val: &str, is_status: bool) -> Option<bool> {
    let lower = val.trim().to_ascii_lowercase();
    if !is_status {
        if matches!(lower.as_str(), "true" | "1" | "yes" | "y") {
            return Some(true);
        }
        if matches!(lower.as_str(), "false" | "0" | "no" | "n") {
            return Some(false);
        }
    } else {
        if lower.contains("ignor")
            || lower.contains("exclud")
            || lower.contains("delet")
            || lower.contains("skip")
            || lower == "inactive"
        {
            return Some(true);
        }
        if !lower.is_empty() {
            return Some(false);
        }
    }
    None
}

fn parse_ignored_flag(row_el: &XmlElement) -> bool {
    if let Some(flag) = row_el.field_ci(&["ignored", "ignore", "excluded", "exclude", "isIgnored"])
    {
        if let Some(b) = parse_ignored_str(flag, false) {
            return b;
        }
    }
    if let Some(status) = row_el.field_ci(&["status", "state", "rowStatus"]) {
        if let Some(b) = parse_ignored_str(status, true) {
            return b;
        }
    }
    false
}

fn is_missing_response_value(s: &str) -> bool {
    let t = s.trim();
    t.is_empty()
        || t.eq_ignore_ascii_case("na")
        || t.eq_ignore_ascii_case("n/a")
        || t.eq_ignore_ascii_case("null")
        || t.eq_ignore_ascii_case("nan")
        || t.eq_ignore_ascii_case("none")
        || t.eq_ignore_ascii_case("missing")
        || t == "-"
        || t == "."
        || t == "*"
}

fn match_factor_index(key: &str, drafts: &[ParsedFactorDraft]) -> Option<usize> {
    let k = key.trim();
    if k.is_empty() {
        return None;
    }
    if let Some(i) = drafts.iter().position(|f| f.id.eq_ignore_ascii_case(k)) {
        return Some(i);
    }
    if let Some(i) = drafts
        .iter()
        .position(|f| f.xml_id.as_deref().map(|x| x.eq_ignore_ascii_case(k)).unwrap_or(false))
    {
        return Some(i);
    }
    if let Some(i) = drafts.iter().position(|f| f.name.eq_ignore_ascii_case(k)) {
        return Some(i);
    }
    // Check "F1"/"X1" (1-based) patterns
    if let Some(rest) = k
        .strip_prefix('F')
        .or_else(|| k.strip_prefix('f'))
        .or_else(|| k.strip_prefix('X'))
        .or_else(|| k.strip_prefix('x'))
    {
        if let Ok(one_based) = rest.parse::<usize>() {
            if one_based >= 1 && one_based <= drafts.len() {
                return Some(one_based - 1);
            }
        }
    }
    None
}

fn match_response_index(key: &str, responses: &[ParsedResponseDraft]) -> Option<usize> {
    let k = key.trim();
    if k.is_empty() {
        return None;
    }
    if let Some(i) = responses
        .iter()
        .position(|r| r.def.id.eq_ignore_ascii_case(k))
    {
        return Some(i);
    }
    if let Some(i) = responses.iter().position(|r| {
        r.xml_id
            .as_deref()
            .map(|x| x.eq_ignore_ascii_case(k))
            .unwrap_or(false)
    }) {
        return Some(i);
    }
    if let Some(i) = responses
        .iter()
        .position(|r| r.def.name.eq_ignore_ascii_case(k))
    {
        return Some(i);
    }
    if let Some(rest) = k
        .strip_prefix('R')
        .or_else(|| k.strip_prefix('r'))
        .or_else(|| k.strip_prefix('Y'))
        .or_else(|| k.strip_prefix('y'))
    {
        if let Ok(one_based) = rest.parse::<usize>() {
            if one_based >= 1 && one_based <= responses.len() {
                return Some(one_based - 1);
            }
        }
    }
    None
}

fn element_scalar_value(el: &XmlElement) -> String {
    let t = el.text_trimmed();
    if !t.is_empty() {
        return t.to_string();
    }
    if let Some(v) = el.attr_ci("value").or_else(|| el.attr_ci("val")) {
        return v.trim().to_string();
    }
    String::new()
}

fn fill_from_container(
    container: &XmlElement,
    slots: &mut [Option<String>],
    matcher: impl Fn(&str) -> Option<usize>,
) {
    if !container.children.is_empty() {
        let mut positional = 0usize;
        for child in &container.children {
            let val = element_scalar_value(child);
            let matched = child
                .attr_ci("id")
                .or_else(|| child.attr_ci("name"))
                .or_else(|| child.attr_ci("col"))
                .or_else(|| child.attr_ci("symbol"))
                .and_then(&matcher)
                .or_else(|| {
                    child
                        .attr_ci("index")
                        .and_then(|s| s.trim().parse::<usize>().ok())
                        .and_then(|idx| {
                            if idx < slots.len() {
                                Some(idx)
                            } else if idx >= 1 && idx - 1 < slots.len() {
                                Some(idx - 1)
                            } else {
                                None
                            }
                        })
                })
                .or_else(|| matcher(child.local_name()));

            if let Some(idx) = matched {
                slots[idx] = Some(val);
            } else {
                while positional < slots.len() && slots[positional].is_some() {
                    positional += 1;
                }
                if positional < slots.len() {
                    slots[positional] = Some(val);
                    positional += 1;
                }
            }
        }
    } else if !container.text_trimmed().is_empty() {
        let text = container.text_trimmed();
        let delim = if text.contains('\t') {
            '\t'
        } else if text.contains(';') {
            ';'
        } else {
            ','
        };
        for (i, part) in text.split(delim).enumerate() {
            if i < slots.len() && slots[i].is_none() {
                slots[i] = Some(part.trim().to_string());
            }
        }
    }
}

struct ParsedRowRaw {
    std_order: usize,
    run_order: usize,
    block: usize,
    point_type: PointType,
    factor_cells: Vec<Option<String>>,
    response_cells: Vec<Option<String>>,
    ignored: bool,
    note: String,
}

fn parse_raw_row(
    row_el: &XmlElement,
    row_idx: usize,
    drafts: &[ParsedFactorDraft],
    responses: &[ParsedResponseDraft],
    block_names: &mut Vec<String>,
) -> ParsedRowRaw {
    let mut std_order = row_el
        .field_ci(&[
            "std",
            "stdOrder",
            "std_order",
            "standard",
            "standardOrder",
            "standard_order",
            "stdId",
        ])
        .and_then(|s| s.parse::<usize>().ok());

    let mut run_order = row_el
        .field_ci(&[
            "runOrder",
            "run_order",
            "runNumber",
            "run_number",
            "order",
            "run",
        ])
        .and_then(|s| s.parse::<usize>().ok());

    let mut block = row_el
        .field_ci(&["block", "blockId", "block_id", "blk", "blockNumber"])
        .map(|s| parse_block_number(s, block_names));

    let mut point_type = row_el
        .field_ci(&[
            "pointType",
            "point_type",
            "spaceType",
            "space_type",
            "buildType",
            "type",
        ])
        .and_then(parse_point_type);

    let mut ignored = parse_ignored_flag(row_el);

    let mut note = row_el
        .field_ci(&["note", "notes", "comment", "comments", "memo"])
        .unwrap_or("")
        .to_string();

    let mut factor_cells: Vec<Option<String>> = vec![None; drafts.len()];
    let mut response_cells: Vec<Option<String>> = vec![None; responses.len()];

    // Strategy 1: Nested <Factors>/<FactorValues>/<Inputs> and <Responses>/<ResponseValues>/<Outputs>
    if let Some(fc) = row_el
        .child_ci("Factors")
        .or_else(|| row_el.child_ci("FactorValues"))
        .or_else(|| row_el.child_ci("Inputs"))
    {
        fill_from_container(fc, &mut factor_cells, |k| match_factor_index(k, drafts));
    }
    if let Some(rc) = row_el
        .child_ci("Responses")
        .or_else(|| row_el.child_ci("ResponseValues"))
        .or_else(|| row_el.child_ci("Outputs"))
    {
        fill_from_container(rc, &mut response_cells, |k| {
            match_response_index(k, responses)
        });
    }

    // Strategy 2: Direct <Factor>/<F> and <Response>/<R> children
    let mut f_pos = 0usize;
    let mut r_pos = 0usize;
    for child in &row_el.children {
        if child.tag_eq_ci("Factor") || child.tag_eq_ci("F") {
            let val = element_scalar_value(child);
            let idx = child
                .attr_ci("id")
                .or_else(|| child.attr_ci("name"))
                .or_else(|| child.attr_ci("symbol"))
                .or_else(|| child.attr_ci("col"))
                .and_then(|k| match_factor_index(k, drafts))
                .or_else(|| {
                    while f_pos < factor_cells.len() && factor_cells[f_pos].is_some() {
                        f_pos += 1;
                    }
                    if f_pos < factor_cells.len() {
                        let cur = f_pos;
                        f_pos += 1;
                        Some(cur)
                    } else {
                        None
                    }
                });
            if let Some(i) = idx {
                if factor_cells[i].is_none() {
                    factor_cells[i] = Some(val);
                }
            }
        } else if child.tag_eq_ci("Response") || child.tag_eq_ci("R") {
            let val = element_scalar_value(child);
            let idx = child
                .attr_ci("id")
                .or_else(|| child.attr_ci("name"))
                .or_else(|| child.attr_ci("symbol"))
                .or_else(|| child.attr_ci("col"))
                .and_then(|k| match_response_index(k, responses))
                .or_else(|| {
                    while r_pos < response_cells.len() && response_cells[r_pos].is_some() {
                        r_pos += 1;
                    }
                    if r_pos < response_cells.len() {
                        let cur = r_pos;
                        r_pos += 1;
                        Some(cur)
                    } else {
                        None
                    }
                });
            if let Some(i) = idx {
                if response_cells[i].is_none() {
                    response_cells[i] = Some(val);
                }
            }
        }
    }

    // Strategy 3: Generic <Cell>/<Col>/<Column>/<Value>/<V> children
    let mut cell_pos = 0usize;
    let total_cols = factor_cells.len() + response_cells.len();
    for child in &row_el.children {
        if child.tag_eq_ci("Cell")
            || child.tag_eq_ci("Col")
            || child.tag_eq_ci("Column")
            || child.tag_eq_ci("Value")
            || child.tag_eq_ci("V")
        {
            let val = element_scalar_value(child);
            let key = child
                .attr_ci("col")
                .or_else(|| child.attr_ci("id"))
                .or_else(|| child.attr_ci("name"))
                .or_else(|| child.attr_ci("field"))
                .or_else(|| child.attr_ci("ref"));
            if let Some(k) = key {
                if let Some(fi) = match_factor_index(k, drafts) {
                    if factor_cells[fi].is_none() {
                        factor_cells[fi] = Some(val);
                    }
                    continue;
                }
                if let Some(ri) = match_response_index(k, responses) {
                    if response_cells[ri].is_none() {
                        response_cells[ri] = Some(val);
                    }
                    continue;
                }
                // Named metadata cell fallback (e.g. <Cell name="Std">1</Cell>)
                let kl = k.trim().to_ascii_lowercase();
                match kl.as_str() {
                    "std" | "stdorder" | "std_order" | "standard" | "standardorder" => {
                        if std_order.is_none() {
                            std_order = val.parse::<usize>().ok();
                        }
                    }
                    "run" | "runorder" | "run_order" | "order" | "runnumber" => {
                        if run_order.is_none() {
                            run_order = val.parse::<usize>().ok();
                        }
                    }
                    "block" | "blockid" | "block_id" | "blk" => {
                        if block.is_none() {
                            block = Some(parse_block_number(&val, block_names));
                        }
                    }
                    "pointtype" | "point_type" | "spacetype" | "space_type" | "type" => {
                        if point_type.is_none() {
                            point_type = parse_point_type(&val);
                        }
                    }
                    "ignored" | "ignore" | "excluded" => {
                        if let Some(b) = parse_ignored_str(&val, false) {
                            ignored = b;
                        }
                    }
                    "status" | "state" | "rowstatus" => {
                        if let Some(b) = parse_ignored_str(&val, true) {
                            ignored = b;
                        }
                    }
                    "note" | "notes" | "comment" | "comments" => {
                        if note.is_empty() {
                            note = val;
                        }
                    }
                    _ => {}
                }
                continue;
            }

            // Positional fallback across [factors..., responses...]
            while cell_pos < total_cols {
                if cell_pos < factor_cells.len() {
                    if factor_cells[cell_pos].is_none() {
                        factor_cells[cell_pos] = Some(val);
                        cell_pos += 1;
                        break;
                    }
                } else {
                    let ri = cell_pos - factor_cells.len();
                    if response_cells[ri].is_none() {
                        response_cells[ri] = Some(val);
                        cell_pos += 1;
                        break;
                    }
                }
                cell_pos += 1;
            }
        }
    }

    // Strategy 4: Direct child tags named after factor/response IDs or names (e.g. <A>80</A>, <R1>75</R1>)
    for child in &row_el.children {
        if !child.children.is_empty() {
            continue;
        }
        let tag = child.local_name();
        if is_row_metadata_key(tag) {
            continue;
        }
        if let Some(fi) = match_factor_index(tag, drafts) {
            if factor_cells[fi].is_none() {
                factor_cells[fi] = Some(element_scalar_value(child));
            }
        } else if let Some(ri) = match_response_index(tag, responses) {
            if response_cells[ri].is_none() {
                response_cells[ri] = Some(element_scalar_value(child));
            }
        }
    }

    // Strategy 5: Attributes named after factor/response IDs or names (e.g. A="80" R1="75")
    for (k, v) in &row_el.attributes {
        let local_k = local_name_of(k);
        if is_row_metadata_key(local_k) {
            continue;
        }
        if let Some(fi) = match_factor_index(local_k, drafts) {
            if factor_cells[fi].is_none() {
                factor_cells[fi] = Some(v.trim().to_string());
            }
        } else if let Some(ri) = match_response_index(local_k, responses) {
            if response_cells[ri].is_none() {
                response_cells[ri] = Some(v.trim().to_string());
            }
        }
    }

    // Strategy 6: Compact delimited row text fallback (e.g. <Row>80,170,76.5</Row>)
    if row_el.children.is_empty()
        && factor_cells.iter().all(|c| c.is_none())
        && !row_el.text_trimmed().is_empty()
    {
        let text = row_el.text_trimmed();
        let delim = if text.contains('\t') {
            '\t'
        } else if text.contains(';') {
            ';'
        } else {
            ','
        };
        let parts: Vec<&str> = text.split(delim).map(str::trim).collect();
        for (i, part) in parts.into_iter().enumerate() {
            if i < factor_cells.len() {
                factor_cells[i] = Some(part.to_string());
            } else {
                let ri = i - factor_cells.len();
                if ri < response_cells.len() {
                    response_cells[ri] = Some(part.to_string());
                }
            }
        }
    }

    ParsedRowRaw {
        std_order: std_order.unwrap_or(row_idx + 1),
        run_order: run_order.unwrap_or(row_idx + 1),
        block: block.unwrap_or(1),
        point_type: point_type.unwrap_or(PointType::Custom),
        factor_cells,
        response_cells,
        ignored,
        note,
    }
}

/// Import a Stat-Ease Design-Expert `.dxpx` XML document into a [`DesignTable`].
///
/// Supports Design-Expert v11–v13 XML naming variations including `<Design>`, `<Factors>/<Factor>`,
/// `<Responses>/<Response>`, `<Runs>/<Run>` and `<DesignData>/<Row>`, numeric Low/High & categoric
/// `<Level>` definitions, `<Block>`, `<Std>`, `<Run>`, `<Ignored>`/`<Status>`, missing response
/// cells, and both attribute-based and child-element encodings.
pub fn import_dxpx(xml: &str) -> DoeResult<DesignTable> {
    let root = parse_xml(xml)?;

    let design_el = if root.tag_eq_ci("Design") {
        &root
    } else if let Some(d) = root.find_descendant_ci("Design") {
        d
    } else if let Some(e) = root.find_descendant_ci("Experiment") {
        e
    } else {
        &root
    };

    let name = design_el
        .field_ci(&["name", "title", "designName", "studyName", "projectName"])
        .or_else(|| root.field_ci(&["name", "title", "designName", "studyName", "projectName"]))
        .filter(|s| !s.is_empty())
        .unwrap_or("Imported DX Design")
        .to_string();

    let notes = design_el
        .field_ci(&["notes", "note", "comments", "comment", "description"])
        .or_else(|| root.field_ci(&["notes", "note", "comments", "comment", "description"]))
        .unwrap_or("")
        .to_string();

    let explicit_kind = design_el
        .field_ci(&[
            "designType",
            "type",
            "kind",
            "subType",
            "studyType",
            "modelType",
        ])
        .and_then(parse_design_kind)
        .or_else(|| {
            root.field_ci(&["designType", "type", "kind", "subType", "studyType"])
                .and_then(parse_design_kind)
        });

    // Extract factors
    let factor_elements: Vec<&XmlElement> =
        if let Some(container) = find_section_outside_runs(design_el, FACTOR_CONTAINER_TAGS) {
            container
                .children
                .iter()
                .filter(|c| is_tag_in(c, FACTOR_ITEM_TAGS))
                .collect()
        } else {
            design_el
                .children
                .iter()
                .filter(|c| is_tag_in(c, FACTOR_ITEM_TAGS))
                .collect()
        };

    if factor_elements.is_empty() {
        return Err(DoeError::ParseError(
            "DXPX document contains no factor definitions".to_string(),
        ));
    }

    let mut drafts = Vec::with_capacity(factor_elements.len());
    for (idx, fel) in factor_elements.iter().enumerate() {
        drafts.push(parse_factor_draft(fel, idx)?);
    }

    // Extract responses
    let response_elements: Vec<&XmlElement> =
        if let Some(container) = find_section_outside_runs(design_el, RESPONSE_CONTAINER_TAGS) {
            container
                .children
                .iter()
                .filter(|c| is_tag_in(c, RESPONSE_ITEM_TAGS))
                .collect()
        } else {
            design_el
                .children
                .iter()
                .filter(|c| is_tag_in(c, RESPONSE_ITEM_TAGS))
                .collect()
        };

    let response_drafts: Vec<ParsedResponseDraft> = response_elements
        .iter()
        .enumerate()
        .map(|(idx, rel)| parse_response_draft(rel, idx))
        .collect();

    // Extract runs / rows
    let row_elements: Vec<&XmlElement> = if let Some(container) = find_runs_container(design_el)
        .or_else(|| find_runs_container(&root))
    {
        container
            .children
            .iter()
            .filter(|c| is_tag_in(c, ROW_ITEM_TAGS))
            .collect()
    } else {
        design_el
            .children
            .iter()
            .filter(|c| is_tag_in(c, ROW_ITEM_TAGS))
            .collect()
    };

    if row_elements.is_empty() {
        return Err(DoeError::ParseError(
            "DXPX document contains no experimental runs".to_string(),
        ));
    }

    let mut block_names: Vec<String> = Vec::new();
    let mut raw_rows = Vec::with_capacity(row_elements.len());
    for (idx, row_el) in row_elements.iter().enumerate() {
        raw_rows.push(parse_raw_row(
            row_el,
            idx,
            &drafts,
            &response_drafts,
            &mut block_names,
        ));
    }

    let responses: Vec<ResponseDef> = response_drafts.into_iter().map(|r| r.def).collect();

    // Finalize factor types (resolve any Unknown hints from row data, compute missing bounds/levels).
    let mut factors: Vec<FactorDef> = Vec::with_capacity(drafts.len());
    for (fi, draft) in drafts.iter().enumerate() {
        let mut cells: Vec<&str> = Vec::with_capacity(raw_rows.len());
        for (ri, r) in raw_rows.iter().enumerate() {
            let cell = r.factor_cells[fi]
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .ok_or_else(|| {
                    DoeError::ParseError(format!(
                        "Missing value for factor '{}' in run {}",
                        draft.name,
                        ri + 1
                    ))
                })?;
            cells.push(cell);
        }

        let is_numeric = match draft.hint {
            ParsedFactorKindHint::Numeric => true,
            ParsedFactorKindHint::Categoric => false,
            ParsedFactorKindHint::Unknown => cells
                .iter()
                .all(|c| c.parse::<f64>().map(|v| v.is_finite()).unwrap_or(false)),
        };

        let kind = if is_numeric {
            let mut min_v = f64::INFINITY;
            let mut max_v = f64::NEG_INFINITY;
            for (ri, c) in cells.iter().enumerate() {
                let v = c.parse::<f64>().map_err(|_| {
                    DoeError::ParseError(format!(
                        "Invalid numeric value '{}' for factor '{}' in run {}",
                        c,
                        draft.name,
                        ri + 1
                    ))
                })?;
                if !v.is_finite() {
                    return Err(DoeError::ParseError(format!(
                        "Non-finite numeric value '{}' for factor '{}' in run {}",
                        c,
                        draft.name,
                        ri + 1
                    )));
                }
                if v < min_v {
                    min_v = v;
                }
                if v > max_v {
                    max_v = v;
                }
            }
            let (low, high) = draft.explicit_bounds.unwrap_or((min_v, max_v));
            FactorType::Numeric { low, high }
        } else {
            let mut levels = draft.levels.clone();
            for &c in &cells {
                if !levels.iter().any(|l| l == c) {
                    levels.push(c.to_string());
                }
            }
            FactorType::Categoric { levels }
        };

        factors.push(FactorDef {
            id: draft.id.clone(),
            name: draft.name.clone(),
            units: draft.units.clone(),
            kind,
        });
    }

    // Build typed RunRows
    let mut rows: Vec<RunRow> = Vec::with_capacity(raw_rows.len());
    for (ri, raw) in raw_rows.into_iter().enumerate() {
        let mut row_factors = Vec::with_capacity(factors.len());
        for (fi, fdef) in factors.iter().enumerate() {
            let cell = raw.factor_cells[fi].as_deref().unwrap_or("").trim();
            match &fdef.kind {
                FactorType::Numeric { .. } => {
                    let v = cell.parse::<f64>().map_err(|_| {
                        DoeError::ParseError(format!(
                            "Invalid numeric value '{}' for factor '{}' in run {}",
                            cell,
                            fdef.name,
                            ri + 1
                        ))
                    })?;
                    row_factors.push(FactorValue::Numeric(v));
                }
                FactorType::Categoric { .. } => {
                    row_factors.push(FactorValue::Categoric(cell.to_string()));
                }
            }
        }

        let mut row_responses = Vec::with_capacity(responses.len());
        for (resp_i, rdef) in responses.iter().enumerate() {
            match raw.response_cells[resp_i].as_deref() {
                None => row_responses.push(None),
                Some(cell) if is_missing_response_value(cell) => row_responses.push(None),
                Some(cell) => {
                    let v = cell.trim().parse::<f64>().map_err(|_| {
                        DoeError::ParseError(format!(
                            "Invalid numeric response '{}' for '{}' in run {}",
                            cell.trim(),
                            rdef.name,
                            ri + 1
                        ))
                    })?;
                    if !v.is_finite() {
                        return Err(DoeError::ParseError(format!(
                            "Non-finite numeric response '{}' for '{}' in run {}",
                            cell.trim(),
                            rdef.name,
                            ri + 1
                        )));
                    }
                    row_responses.push(Some(v));
                }
            }
        }

        rows.push(RunRow {
            std_order: raw.std_order,
            run_order: raw.run_order,
            block: raw.block,
            point_type: raw.point_type,
            factors: row_factors,
            responses: row_responses,
            ignored: raw.ignored,
            note: raw.note,
        });
    }

    let kind = explicit_kind.unwrap_or_else(|| {
        if rows.iter().any(|r| r.point_type == PointType::Axial) {
            DesignKind::CentralComposite
        } else if rows.iter().any(|r| r.point_type == PointType::Edge) {
            DesignKind::BoxBehnken
        } else {
            DesignKind::HistoricalData
        }
    });

    Ok(DesignTable {
        name,
        kind,
        factors,
        responses,
        rows,
        notes,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn xml_parser_handles_prolog_cdata_comments_entities() {
        let xml = r#"<?xml version="1.0" encoding="utf-8"?>
<!-- Header comment -->
<!DOCTYPE Design [ <!ELEMENT Design ANY> ]>
<Design name="Test &amp; Demo" units='&deg;C'>
  <Notes><![CDATA[Yield > 90% & Temp < 200]]></Notes>
  <Empty attr="&#x41;&#66;"/>
</Design>"#;

        let root = parse_xml(xml).expect("parse valid xml");
        assert_eq!(root.tag, "Design");
        assert_eq!(root.attr("name"), Some("Test & Demo"));
        assert_eq!(root.attr("units"), Some("°C"));
        assert_eq!(
            root.child_ci("Notes").unwrap().text_trimmed(),
            "Yield > 90% & Temp < 200"
        );
        assert_eq!(root.child_ci("Empty").unwrap().attr("attr"), Some("AB"));
    }

    #[test]
    fn xml_parser_rejects_malformed_xml() {
        assert!(parse_xml("").is_err());
        assert!(parse_xml("<Design><Factors></Design>").is_err());
        assert!(parse_xml("<Design></Other>").is_err());
        assert!(parse_xml("<Design name=\"unterminated>").is_err());
        assert!(parse_xml("<!-- unclosed comment").is_err());
        assert!(parse_xml("<A/><B/>").is_err());
        assert!(parse_xml("<A>&unknown;</A>").is_err());
    }

    #[test]
    fn import_dxpx_v13_runs_layout() {
        let xml = r#"<?xml version="1.0" encoding="UTF-8"?>
<DesignExpert version="13.0">
  <Design name="Reactor CCD" type="Central Composite">
    <Notes>Montgomery pilot study</Notes>
    <Factors>
      <Factor id="A" name="Time" units="min" type="Numeric" low="80" high="90" />
      <Factor id="B" name="Catalyst" units="" type="Categoric">
        <Levels>
          <Level>Alpha</Level>
          <Level>Beta</Level>
        </Levels>
      </Factor>
    </Factors>
    <Responses>
      <Response id="R1" name="Yield" units="%" />
      <Response id="R2" name="Viscosity" units="cP" />
    </Responses>
    <Runs>
      <Run std="1" run="3" block="Block 1" pointType="Factorial">
        <Factors>
          <Factor id="A">80</Factor>
          <Factor id="B">Alpha</Factor>
        </Factors>
        <Responses>
          <Response id="R1">76.5</Response>
          <Response id="R2">62.0</Response>
        </Responses>
      </Run>
      <Run std="2" run="1" block="Block 2" pointType="Axial" ignored="true" note="valve stuck">
        <Factors>
          <Factor id="A">92.07</Factor>
          <Factor id="B">Beta</Factor>
        </Factors>
        <Responses>
          <Response id="R1">NA</Response>
          <Response id="R2"/>
        </Responses>
      </Run>
    </Runs>
  </Design>
</DesignExpert>"#;

        let table = import_dxpx(xml).expect("import v13 dxpx");
        assert_eq!(table.name, "Reactor CCD");
        assert_eq!(table.kind, DesignKind::CentralComposite);
        assert_eq!(table.notes, "Montgomery pilot study");
        assert_eq!(table.factors.len(), 2);
        assert_eq!(
            table.factors[0].kind,
            FactorType::Numeric {
                low: 80.0,
                high: 90.0
            }
        );
        assert_eq!(
            table.factors[1].kind,
            FactorType::Categoric {
                levels: vec!["Alpha".into(), "Beta".into()]
            }
        );
        assert_eq!(table.responses.len(), 2);
        assert_eq!(table.rows.len(), 2);

        let r0 = &table.rows[0];
        assert_eq!(r0.std_order, 1);
        assert_eq!(r0.run_order, 3);
        assert_eq!(r0.block, 1);
        assert_eq!(r0.point_type, PointType::Factorial);
        assert!(!r0.ignored);
        assert_eq!(
            r0.factors,
            vec![
                FactorValue::Numeric(80.0),
                FactorValue::Categoric("Alpha".into())
            ]
        );
        assert_eq!(r0.responses, vec![Some(76.5), Some(62.0)]);

        let r1 = &table.rows[1];
        assert_eq!(r1.std_order, 2);
        assert_eq!(r1.run_order, 1);
        assert_eq!(r1.block, 2);
        assert_eq!(r1.point_type, PointType::Axial);
        assert!(r1.ignored);
        assert_eq!(r1.note, "valve stuck");
        assert_eq!(r1.responses, vec![None, None]);
    }

    #[test]
    fn import_dxpx_v11_designdata_row_variation() {
        let xml = r#"<Design>
  <Name>Screening Study</Name>
  <DesignType>Two-Level Factorial</DesignType>
  <Factors>
    <NumericFactor>
      <Symbol>A</Symbol>
      <Name>Temp</Name>
      <Units>&deg;C</Units>
      <LowActual>150</LowActual>
      <HighActual>200</HighActual>
    </NumericFactor>
    <CategoricFactor>
      <Symbol>B</Symbol>
      <Name>Supplier</Name>
      <Level>S1</Level>
      <Level>S2</Level>
    </CategoricFactor>
  </Factors>
  <Responses>
    <Response>
      <Symbol>R1</Symbol>
      <Name>Strength</Name>
      <Units>MPa</Units>
    </Response>
  </Responses>
  <DesignData>
    <Row>
      <Std>1</Std>
      <Run>2</Run>
      <Block>1</Block>
      <SpaceType>Center</SpaceType>
      <Status>Normal</Status>
      <Cell col="A">175</Cell>
      <Cell col="B">S1</Cell>
      <Cell col="R1">42.5</Cell>
    </Row>
    <Row>
      <Std>2</Std>
      <Run>1</Run>
      <Block>1</Block>
      <SpaceType>Factorial</SpaceType>
      <Status>Ignored</Status>
      <A>200</A>
      <B>S2</B>
      <R1>-</R1>
    </Row>
  </DesignData>
</Design>"#;

        let table = import_dxpx(xml).expect("import v11 dxpx");
        assert_eq!(table.name, "Screening Study");
        assert_eq!(table.kind, DesignKind::TwoLevelFactorial);
        assert_eq!(table.factors[0].units, "°C");
        assert_eq!(table.rows.len(), 2);
        assert_eq!(table.rows[0].point_type, PointType::Center);
        assert!(!table.rows[0].ignored);
        assert_eq!(table.rows[0].responses, vec![Some(42.5)]);
        assert_eq!(table.rows[1].point_type, PointType::Factorial);
        assert!(table.rows[1].ignored);
        assert_eq!(table.rows[1].responses, vec![None]);
    }

    #[test]
    fn import_dxpx_errors_on_missing_factors_or_runs() {
        let no_factors = "<Design><Runs><Run std=\"1\"/></Runs></Design>";
        assert!(matches!(import_dxpx(no_factors), Err(DoeError::ParseError(_))));

        let no_runs =
            "<Design><Factors><Factor id=\"A\" low=\"0\" high=\"1\"/></Factors><Runs/></Design>";
        assert!(matches!(import_dxpx(no_runs), Err(DoeError::ParseError(_))));
    }

    #[test]
    fn import_dxpx_variations_numeric_ids_cells_attributes_and_utf8() {
        // Multi-byte UTF-8 tag must not panic during prolog/DOCTYPE check
        let utf8_xml = "<実験><値>42</値></実験>";
        let parsed = parse_xml(utf8_xml).expect("parse utf8 tag");
        assert_eq!(parsed.tag, "実験");

        // Numeric id="0" + symbol="A", named <Cell> metadata, and factor named "Type"
        let xml = r#"<Design name="Numeric ID &amp; Cells">
  <Factors>
    <Factor id="0" symbol="A" name="Temp" />
    <Factor id="1" symbol="B" name="Type" type="Categoric" />
  </Factors>
  <Responses>
    <Response id="0" symbol="R1" name="Yield" />
  </Responses>
  <DesignData>
    <Row type="Factorial">
      <Cell name="Std">1</Cell>
      <Cell name="Run">2</Cell>
      <Cell name="Block">Block 2</Cell>
      <Cell name="Status">Ignored</Cell>
      <Factor id="0">100</Factor>
      <Factor id="1">CatX</Factor>
      <Response id="0">81.5</Response>
    </Row>
    <Row type="Center" A="150" B="CatY" R1="90.0" />
  </DesignData>
</Design>"#;

        let table = import_dxpx(xml).expect("import variations");
        assert_eq!(table.factors[0].id, "A");
        assert_eq!(table.factors[1].id, "B");
        assert_eq!(
            table.factors[0].kind,
            FactorType::Numeric {
                low: 100.0,
                high: 150.0
            }
        );
        assert_eq!(
            table.factors[1].kind,
            FactorType::Categoric {
                levels: vec!["CatX".into(), "CatY".into()]
            }
        );
        assert_eq!(table.responses[0].id, "R1");
        assert_eq!(table.rows[0].std_order, 1);
        assert_eq!(table.rows[0].run_order, 2);
        assert_eq!(table.rows[0].block, 2);
        assert!(table.rows[0].ignored);
        assert_eq!(
            table.rows[0].factors[1],
            FactorValue::Categoric("CatX".into())
        );
        assert_eq!(table.rows[1].point_type, PointType::Center);
        assert_eq!(table.rows[1].responses, vec![Some(90.0)]);

        // Compact CSV-style <Row> text fallback
        let compact = r#"<Design name="Compact">
  <Factors>
    <Factor id="A" name="X" low="0" high="10" />
  </Factors>
  <Responses>
    <Response id="R1" name="Y" />
  </Responses>
  <DesignData>
    <Row>0, 12.5</Row>
    <Row>10, 25.0</Row>
  </DesignData>
</Design>"#;
        let t2 = import_dxpx(compact).expect("import compact rows");
        assert_eq!(t2.rows.len(), 2);
        assert_eq!(t2.rows[1].factors, vec![FactorValue::Numeric(10.0)]);
        assert_eq!(t2.rows[1].responses, vec![Some(25.0)]);
    }

    #[test]
    fn parse_design_kind_dsd_and_d_optimal() {
        assert_eq!(
            parse_design_kind("Definitive Screening"),
            Some(DesignKind::DefinitiveScreening)
        );
        assert_eq!(
            parse_design_kind("DefinitiveScreening"),
            Some(DesignKind::DefinitiveScreening)
        );
        assert_eq!(parse_design_kind("DSD"), Some(DesignKind::DefinitiveScreening));
        assert_eq!(parse_design_kind("D-Optimal"), Some(DesignKind::DOptimal));
        assert_eq!(parse_design_kind("DOptimal"), Some(DesignKind::DOptimal));
        assert_eq!(
            parse_design_kind("Optimal (Custom)"),
            Some(DesignKind::DOptimal)
        );
        assert_eq!(
            parse_design_kind("Historical Data"),
            Some(DesignKind::HistoricalData)
        );
    }
}

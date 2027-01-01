use std::collections::BTreeMap;

/// Kind of experimental design.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DesignKind {
    TwoLevelFactorial,
    FractionalFactorial,
    PlackettBurman,
    GeneralFactorial,
    CentralComposite,
    BoxBehnken,
    DefinitiveScreening,
    DOptimal,
    HistoricalData,
}

impl DesignKind {
    pub fn as_str(&self) -> &'static str {
        match self {
            DesignKind::TwoLevelFactorial => "TwoLevelFactorial",
            DesignKind::FractionalFactorial => "FractionalFactorial",
            DesignKind::PlackettBurman => "PlackettBurman",
            DesignKind::GeneralFactorial => "GeneralFactorial",
            DesignKind::CentralComposite => "CentralComposite",
            DesignKind::BoxBehnken => "BoxBehnken",
            DesignKind::DefinitiveScreening => "DefinitiveScreening",
            DesignKind::DOptimal => "DOptimal",
            DesignKind::HistoricalData => "HistoricalData",
        }
    }
}

/// Factor definition: either continuous Numeric or nominal Categoric.
#[derive(Debug, Clone, PartialEq)]
pub enum FactorType {
    Numeric {
        low: f64,
        high: f64,
    },
    Categoric {
        levels: Vec<String>,
    },
}

#[derive(Debug, Clone, PartialEq)]
pub struct FactorDef {
    /// Short Design-Expert style symbol ("A", "B", ..., "AA", etc.)
    pub id: String,
    pub name: String,
    pub units: String,
    pub kind: FactorType,
}

impl FactorDef {
    pub fn numeric(id: impl Into<String>, name: impl Into<String>, units: impl Into<String>, low: f64, high: f64) -> Self {
        Self {
            id: id.into(),
            name: name.into(),
            units: units.into(),
            kind: FactorType::Numeric { low, high },
        }
    }

    pub fn categoric(
        id: impl Into<String>,
        name: impl Into<String>,
        units: impl Into<String>,
        levels: Vec<String>,
    ) -> Self {
        Self {
            id: id.into(),
            name: name.into(),
            units: units.into(),
            kind: FactorType::Categoric { levels },
        }
    }

    pub fn is_numeric(&self) -> bool {
        matches!(self.kind, FactorType::Numeric { .. })
    }

    pub fn is_categoric(&self) -> bool {
        matches!(self.kind, FactorType::Categoric { .. })
    }

    /// Degrees of freedom for a single main effect of this factor.
    pub fn main_df(&self) -> usize {
        match &self.kind {
            FactorType::Numeric { .. } => 1,
            FactorType::Categoric { levels } => levels.len().saturating_sub(1),
        }
    }

    /// Midpoint and half-range for numeric coding x = (X - mid) / half_range.
    pub fn numeric_coding_params(&self) -> Option<(f64, f64)> {
        match self.kind {
            FactorType::Numeric { low, high } => {
                let mid = 0.5 * (high + low);
                let half = 0.5 * (high - low);
                Some((mid, half))
            }
            FactorType::Categoric { .. } => None,
        }
    }

    pub fn encode_numeric(&self, actual: f64) -> Option<f64> {
        let (mid, half) = self.numeric_coding_params()?;
        if half.abs() < 1e-15 {
            Some(0.0)
        } else {
            Some((actual - mid) / half)
        }
    }

    pub fn decode_numeric(&self, coded: f64) -> Option<f64> {
        let (mid, half) = self.numeric_coding_params()?;
        Some(mid + coded * half)
    }
}

/// Value of a factor in a specific experimental run.
#[derive(Debug, Clone, PartialEq)]
pub enum FactorValue {
    Numeric(f64),
    Categoric(String),
}

impl FactorValue {
    pub fn as_f64(&self) -> Option<f64> {
        match self {
            FactorValue::Numeric(v) => Some(*v),
            FactorValue::Categoric(_) => None,
        }
    }

    pub fn as_str(&self) -> Option<&str> {
        match self {
            FactorValue::Categoric(s) => Some(s.as_str()),
            FactorValue::Numeric(_) => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct ResponseDef {
    pub id: String,
    pub name: String,
    pub units: String,
}

impl ResponseDef {
    pub fn new(id: impl Into<String>, name: impl Into<String>, units: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            name: name.into(),
            units: units.into(),
        }
    }
}

/// Point classification inside a DOE run table.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PointType {
    Factorial,
    Axial,
    Center,
    Vertex,
    Edge,
    Custom,
}

impl PointType {
    pub fn as_str(&self) -> &'static str {
        match self {
            PointType::Factorial => "Factorial",
            PointType::Axial => "Axial",
            PointType::Center => "Center",
            PointType::Vertex => "Vertex",
            PointType::Edge => "Edge",
            PointType::Custom => "Custom",
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct RunRow {
    pub std_order: usize,
    pub run_order: usize,
    pub block: usize,
    pub point_type: PointType,
    pub factors: Vec<FactorValue>,
    /// Optional numeric response per ResponseDef (None = missing measurement).
    pub responses: Vec<Option<f64>>,
    /// If true, run is ignored during analysis without deleting data (Design-Expert style).
    pub ignored: bool,
    pub note: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct DesignTable {
    pub name: String,
    pub kind: DesignKind,
    pub factors: Vec<FactorDef>,
    pub responses: Vec<ResponseDef>,
    pub rows: Vec<RunRow>,
    pub notes: String,
}

impl DesignTable {
    pub fn num_blocks(&self) -> usize {
        let mut blocks: Vec<usize> = self.rows.iter().filter(|r| !r.ignored).map(|r| r.block).collect();
        blocks.sort_unstable();
        blocks.dedup();
        blocks.len().max(1)
    }

    pub fn block_ids(&self) -> Vec<usize> {
        let mut blocks: Vec<usize> = self.rows.iter().filter(|r| !r.ignored).map(|r| r.block).collect();
        blocks.sort_unstable();
        blocks.dedup();
        blocks
    }
}

/// A model term represented as sorted `(factor_index, exponent)` pairs.
/// E.g., `[(0, 1)]` -> A, `[(0, 1), (1, 1)]` -> AB, `[(0, 2)]` -> A^2, `[(0, 2), (1, 1)]` -> A^2B.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ModelTerm {
    pub powers: Vec<(usize, u8)>,
}

impl ModelTerm {
    pub fn new(mut powers: Vec<(usize, u8)>) -> Self {
        powers.retain(|&(_, exp)| exp > 0);
        powers.sort_by_key(|&(idx, _)| idx);
        // Merge duplicate factor indices if present
        let mut merged: Vec<(usize, u8)> = Vec::with_capacity(powers.len());
        for (idx, exp) in powers {
            if let Some(last) = merged.last_mut() {
                if last.0 == idx {
                    last.1 = last.1.saturating_add(exp);
                    continue;
                }
            }
            merged.push((idx, exp));
        }
        Self { powers: merged }
    }

    pub fn main(factor_idx: usize) -> Self {
        Self::new(vec![(factor_idx, 1)])
    }

    pub fn quadratic(factor_idx: usize) -> Self {
        Self::new(vec![(factor_idx, 2)])
    }

    pub fn interaction2(i: usize, j: usize) -> Self {
        Self::new(vec![(i, 1), (j, 1)])
    }

    pub fn total_degree(&self) -> u8 {
        self.powers.iter().map(|&(_, e)| e).sum()
    }

    /// True if `self` is a proper parent (divisor) of `descendant` in polynomial hierarchy.
    pub fn is_parent_of(&self, descendant: &ModelTerm) -> bool {
        if self.powers.is_empty() || self == descendant {
            return false;
        }
        let desc_map: BTreeMap<usize, u8> = descendant.powers.iter().copied().collect();
        self.powers.iter().all(|&(idx, exp)| {
            desc_map.get(&idx).copied().unwrap_or(0) >= exp
        })
    }

    /// Immediate lower-degree hierarchy parents (reducing one factor's exponent by 1).
    pub fn required_parents(&self) -> Vec<ModelTerm> {
        let mut parents = Vec::new();
        for (pos, &(_, exp)) in self.powers.iter().enumerate() {
            let mut next = self.powers.clone();
            if exp <= 1 {
                next.remove(pos);
            } else {
                next[pos].1 -= 1;
            }
            if !next.is_empty() {
                let p = ModelTerm::new(next);
                if !parents.contains(&p) {
                    parents.push(p);
                }
            }
        }
        parents
    }

    /// All proper ancestors required to keep hierarchy intact.
    pub fn all_ancestors(&self) -> Vec<ModelTerm> {
        let mut out = Vec::new();
        let mut stack = self.required_parents();
        while let Some(t) = stack.pop() {
            if !out.contains(&t) {
                let ps = t.required_parents();
                out.push(t);
                for p in ps {
                    if !out.contains(&p) {
                        stack.push(p);
                    }
                }
            }
        }
        out.sort_by(|a, b| {
            a.total_degree()
                .cmp(&b.total_degree())
                .then_with(|| a.powers.cmp(&b.powers))
        });
        out
    }

    /// Human-readable Design-Expert label, e.g. "A", "AB", "A²", "A²B".
    pub fn label(&self, factors: &[FactorDef]) -> String {
        if self.powers.is_empty() {
            return "Intercept".to_string();
        }
        let mut s = String::new();
        for &(idx, exp) in &self.powers {
            let sym = factors.get(idx).map(|f| f.id.as_str()).unwrap_or("?");
            s.push_str(sym);
            match exp {
                1 => {}
                2 => s.push('²'),
                3 => s.push('³'),
                _ => {
                    s.push('^');
                    s.push_str(&exp.to_string());
                }
            }
        }
        s
    }

    /// ASCII label for equations and programmatic keys, e.g. "A", "A*B", "A^2".
    pub fn ascii_label(&self, factors: &[FactorDef]) -> String {
        if self.powers.is_empty() {
            return "Intercept".to_string();
        }
        let parts: Vec<String> = self
            .powers
            .iter()
            .map(|&(idx, exp)| {
                let sym = factors.get(idx).map(|f| f.id.as_str()).unwrap_or("?");
                if exp == 1 {
                    sym.to_string()
                } else {
                    format!("{}^{}", sym, exp)
                }
            })
            .collect();
        parts.join("*")
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ModelOrder {
    Mean,
    Linear,
    TwoFI,
    Quadratic,
    Cubic,
}

impl ModelOrder {
    pub fn as_str(&self) -> &'static str {
        match self {
            ModelOrder::Mean => "Mean",
            ModelOrder::Linear => "Linear",
            ModelOrder::TwoFI => "2FI",
            ModelOrder::Quadratic => "Quadratic",
            ModelOrder::Cubic => "Cubic",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SumOfSquaresType {
    TypeI,
    TypeII,
    TypeIII,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum TransformSpec {
    None,
    Sqrt { k: f64 },
    NaturalLog { k: f64 },
    Log10 { k: f64 },
    InverseSqrt { k: f64 },
    Inverse { k: f64 },
    Power { lambda: f64, k: f64 },
    Logit { lower: f64, upper: f64 },
    ArcSinSqrt { k: f64 },
}

impl Default for TransformSpec {
    fn default() -> Self {
        TransformSpec::None
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SelectionMethod {
    Manual,
    Backward,
    Forward,
    Stepwise,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SelectionCriterion {
    PValue,
    AICc,
    BIC,
}

#[derive(Debug, Clone, PartialEq)]
pub struct AnalysisConfig {
    pub response_index: usize,
    pub transform: TransformSpec,
    pub terms: Vec<ModelTerm>,
    pub include_blocks: bool,
    pub include_curvature: bool,
    pub ss_type: SumOfSquaresType,
    pub alpha: f64,
}

impl AnalysisConfig {
    pub fn new(response_index: usize, terms: Vec<ModelTerm>) -> Self {
        Self {
            response_index,
            transform: TransformSpec::None,
            terms,
            include_blocks: true,
            include_curvature: false,
            ss_type: SumOfSquaresType::TypeIII,
            alpha: 0.05,
        }
    }
}

/// Generate standard Design-Expert factor IDs: A, B, ..., Z, AA, AB, ...
pub fn factor_symbol(index: usize) -> String {
    let mut n = index + 1;
    let mut chars = Vec::new();
    while n > 0 {
        n -= 1;
        chars.push((b'A' + (n % 26) as u8) as char);
        n /= 26;
    }
    chars.into_iter().rev().collect()
}

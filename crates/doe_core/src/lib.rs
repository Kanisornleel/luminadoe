//! `doe_core` — Pure-Rust, zero-dependency statistical & Design of Experiments (DOE) / ANOVA engine
//! engineered for numerical parity with Stat-Ease Design-Expert.

pub mod anova;
pub mod coding;
pub mod designs;
pub mod diagnostics;
pub mod error;
pub mod evaluation;
pub mod io;
pub mod math;
pub mod optimization;
pub mod prediction;
pub mod transform;
pub mod types;

pub use error::{DoeError, DoeResult};
pub use types::{
    AnalysisConfig, DesignKind, DesignTable, FactorDef, FactorType, FactorValue, ModelOrder,
    ModelTerm, PointType, ResponseDef, RunRow, SelectionCriterion, SelectionMethod,
    SumOfSquaresType, TransformSpec,
};

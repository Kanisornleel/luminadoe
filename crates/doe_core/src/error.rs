use std::fmt;

#[derive(Debug, Clone, PartialEq)]
pub enum DoeError {
    InvalidInput(String),
    InsufficientData(String),
    SingularMatrix(String),
    InvalidTransform(String),
    ConvergenceFailure(String),
    ParseError(String),
}

impl fmt::Display for DoeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            DoeError::InvalidInput(msg) => write!(f, "Invalid input: {}", msg),
            DoeError::InsufficientData(msg) => write!(f, "Insufficient data: {}", msg),
            DoeError::SingularMatrix(msg) => write!(f, "Singular or rank-deficient matrix: {}", msg),
            DoeError::InvalidTransform(msg) => write!(f, "Invalid response transformation: {}", msg),
            DoeError::ConvergenceFailure(msg) => write!(f, "Numerical convergence failed: {}", msg),
            DoeError::ParseError(msg) => write!(f, "Parse error: {}", msg),
        }
    }
}

impl std::error::Error for DoeError {}

pub type DoeResult<T> = Result<T, DoeError>;

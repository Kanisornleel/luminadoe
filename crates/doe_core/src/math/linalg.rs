use crate::error::{DoeError, DoeResult};

/// Dense row-major matrix of f64 values.
#[derive(Debug, Clone, PartialEq)]
pub struct Matrix {
    pub rows: usize,
    pub cols: usize,
    pub data: Vec<f64>,
}

impl Matrix {
    pub fn zeros(rows: usize, cols: usize) -> Self {
        Self {
            rows,
            cols,
            data: vec![0.0; rows * cols],
        }
    }

    pub fn identity(n: usize) -> Self {
        let mut m = Self::zeros(n, n);
        for i in 0..n {
            m.set(i, i, 1.0);
        }
        m
    }

    pub fn from_rows(rows_data: &[Vec<f64>]) -> DoeResult<Self> {
        let rows = rows_data.len();
        if rows == 0 {
            return Ok(Self::zeros(0, 0));
        }
        let cols = rows_data[0].len();
        let mut data = Vec::with_capacity(rows * cols);
        for r in rows_data {
            if r.len() != cols {
                return Err(DoeError::InvalidInput("Inconsistent matrix row lengths".into()));
            }
            data.extend_from_slice(r);
        }
        Ok(Self { rows, cols, data })
    }

    pub fn from_cols(cols_data: &[Vec<f64>]) -> DoeResult<Self> {
        let cols = cols_data.len();
        if cols == 0 {
            return Ok(Self::zeros(0, 0));
        }
        let rows = cols_data[0].len();
        let mut m = Self::zeros(rows, cols);
        for (j, c) in cols_data.iter().enumerate() {
            if c.len() != rows {
                return Err(DoeError::InvalidInput("Inconsistent matrix column lengths".into()));
            }
            for (i, &v) in c.iter().enumerate() {
                m.set(i, j, v);
            }
        }
        Ok(m)
    }

    #[inline]
    pub fn get(&self, r: usize, c: usize) -> f64 {
        self.data[r * self.cols + c]
    }

    #[inline]
    pub fn set(&mut self, r: usize, c: usize, val: f64) {
        self.data[r * self.cols + c] = val;
    }

    pub fn col(&self, c: usize) -> Vec<f64> {
        (0..self.rows).map(|r| self.get(r, c)).collect()
    }

    pub fn row(&self, r: usize) -> Vec<f64> {
        self.data[r * self.cols..(r + 1) * self.cols].to_vec()
    }

    pub fn transpose(&self) -> Self {
        let mut t = Self::zeros(self.cols, self.rows);
        for r in 0..self.rows {
            for c in 0..self.cols {
                t.set(c, r, self.get(r, c));
            }
        }
        t
    }

    pub fn mul(&self, rhs: &Self) -> DoeResult<Self> {
        if self.cols != rhs.rows {
            return Err(DoeError::InvalidInput(format!(
                "Matrix multiply dimension mismatch: ({}x{}) * ({}x{})",
                self.rows, self.cols, rhs.rows, rhs.cols
            )));
        }
        let mut out = Self::zeros(self.rows, rhs.cols);
        for i in 0..self.rows {
            for k in 0..self.cols {
                let a = self.get(i, k);
                if a == 0.0 {
                    continue;
                }
                let out_row = &mut out.data[i * rhs.cols..(i + 1) * rhs.cols];
                let rhs_row = &rhs.data[k * rhs.cols..(k + 1) * rhs.cols];
                for j in 0..rhs.cols {
                    out_row[j] += a * rhs_row[j];
                }
            }
        }
        Ok(out)
    }

    pub fn mul_vec(&self, v: &[f64]) -> DoeResult<Vec<f64>> {
        if self.cols != v.len() {
            return Err(DoeError::InvalidInput(format!(
                "Matrix-vector multiply mismatch: ({}x{}) * ({})",
                self.rows, self.cols, v.len()
            )));
        }
        let mut out = vec![0.0; self.rows];
        for i in 0..self.rows {
            let mut sum = 0.0;
            let row = &self.data[i * self.cols..(i + 1) * self.cols];
            for j in 0..self.cols {
                sum += row[j] * v[j];
            }
            out[i] = sum;
        }
        Ok(out)
    }

    /// Quadratic form x^T * self * x for symmetric self.
    pub fn quad_form(&self, x: &[f64]) -> DoeResult<f64> {
        if self.rows != x.len() || self.cols != x.len() {
            return Err(DoeError::InvalidInput("Quadratic form dimension mismatch".into()));
        }
        let mut total = 0.0;
        for i in 0..self.rows {
            let xi = x[i];
            if xi == 0.0 {
                continue;
            }
            let mut inner = 0.0;
            for j in 0..self.cols {
                inner += self.get(i, j) * x[j];
            }
            total += xi * inner;
        }
        Ok(total)
    }

    pub fn select_cols(&self, indices: &[usize]) -> Self {
        let mut out = Self::zeros(self.rows, indices.len());
        for (new_j, &old_j) in indices.iter().enumerate() {
            for i in 0..self.rows {
                out.set(i, new_j, self.get(i, old_j));
            }
        }
        out
    }

    pub fn drop_cols(&self, drop_indices: &[usize]) -> Self {
        let keep: Vec<usize> = (0..self.cols)
            .filter(|j| !drop_indices.contains(j))
            .collect();
        self.select_cols(&keep)
    }
}

/// Thin Singular Value Decomposition: A = U * diag(s) * V^T
/// where U is (m x k), s has length k = min(m, n) sorted descending, V is (n x k).
#[derive(Debug, Clone)]
pub struct Svd {
    pub u: Matrix,
    pub s: Vec<f64>,
    pub v: Matrix,
}

impl Svd {
    /// Compute thin SVD via One-Sided Jacobi rotations (high relative accuracy even for near-singular DOE matrices).
    pub fn decompose(a: &Matrix) -> Self {
        if a.rows == 0 || a.cols == 0 {
            return Self {
                u: Matrix::zeros(a.rows, 0),
                s: Vec::new(),
                v: Matrix::zeros(a.cols, 0),
            };
        }
        if a.rows < a.cols {
            let at = a.transpose();
            let svd_t = Self::decompose_tall(&at);
            return Self {
                u: svd_t.v,
                s: svd_t.s,
                v: svd_t.u,
            };
        }
        Self::decompose_tall(a)
    }

    fn decompose_tall(a: &Matrix) -> Self {
        let m = a.rows;
        let n = a.cols;
        // Work with column-major copies for fast dot products and Givens rotations
        let mut b: Vec<Vec<f64>> = (0..n).map(|j| a.col(j)).collect();
        let mut v: Vec<Vec<f64>> = (0..n)
            .map(|j| {
                let mut col = vec![0.0; n];
                col[j] = 1.0;
                col
            })
            .collect();

        let eps = 1e-15_f64;
        let max_sweeps = 100;

        for _sweep in 0..max_sweeps {
            let mut max_off = 0.0_f64;
            for p in 0..n {
                for q in (p + 1)..n {
                    let mut app = 0.0;
                    let mut aqq = 0.0;
                    let mut apq = 0.0;
                    for i in 0..m {
                        let bp = b[p][i];
                        let bq = b[q][i];
                        app += bp * bp;
                        aqq += bq * bq;
                        apq += bp * bq;
                    }
                    let denom = (app * aqq).sqrt();
                    if denom == 0.0 {
                        continue;
                    }
                    let rel = apq.abs() / denom;
                    if rel > max_off {
                        max_off = rel;
                    }
                    if rel <= eps {
                        continue;
                    }
                    let tau = (aqq - app) / (2.0 * apq);
                    let t = if tau >= 0.0 {
                        1.0 / (tau + (1.0 + tau * tau).sqrt())
                    } else {
                        -1.0 / (-tau + (1.0 + tau * tau).sqrt())
                    };
                    let c = 1.0 / (1.0 + t * t).sqrt();
                    let s = t * c;

                    for i in 0..m {
                        let bp = b[p][i];
                        let bq = b[q][i];
                        b[p][i] = c * bp - s * bq;
                        b[q][i] = s * bp + c * bq;
                    }
                    for i in 0..n {
                        let vp = v[p][i];
                        let vq = v[q][i];
                        v[p][i] = c * vp - s * vq;
                        v[q][i] = s * vp + c * vq;
                    }
                }
            }
            if max_off <= 1e-14 {
                break;
            }
        }

        // Compute singular values and normalize U columns
        let mut triples: Vec<(f64, Vec<f64>, Vec<f64>)> = Vec::with_capacity(n);
        for j in 0..n {
            let norm = b[j].iter().map(|x| x * x).sum::<f64>().sqrt();
            let u_col = if norm > 0.0 {
                b[j].iter().map(|x| x / norm).collect()
            } else {
                vec![0.0; m]
            };
            triples.push((norm, u_col, v[j].clone()));
        }

        // Sort descending by singular value
        triples.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap_or(std::cmp::Ordering::Equal));

        let mut u_mat = Matrix::zeros(m, n);
        let mut v_mat = Matrix::zeros(n, n);
        let mut s_vec = Vec::with_capacity(n);
        for (j, (sv, u_col, v_col)) in triples.into_iter().enumerate() {
            s_vec.push(sv);
            for i in 0..m {
                u_mat.set(i, j, u_col[i]);
            }
            for i in 0..n {
                v_mat.set(i, j, v_col[i]);
            }
        }

        Self {
            u: u_mat,
            s: s_vec,
            v: v_mat,
        }
    }

    pub fn rank(&self, tol_scale: f64) -> usize {
        let s_max = self.s.first().copied().unwrap_or(0.0);
        if s_max == 0.0 {
            return 0;
        }
        let dim = self.u.rows.max(self.v.rows) as f64;
        let tol = dim * tol_scale * s_max;
        self.s.iter().filter(|&&sv| sv > tol).count()
    }

    /// Compute Moore-Penrose pseudoinverse of (X^T X), i.e., V * diag(1/s^2) * V^T.
    pub fn xtx_pinv(&self, tol_scale: f64) -> Matrix {
        let n = self.v.rows;
        let r = self.rank(tol_scale);
        let mut out = Matrix::zeros(n, n);
        for k in 0..r {
            let inv_s2 = 1.0 / (self.s[k] * self.s[k]);
            for i in 0..n {
                let vik = self.v.get(i, k) * inv_s2;
                for j in 0..n {
                    let cur = out.get(i, j);
                    out.set(i, j, cur + vik * self.v.get(j, k));
                }
            }
        }
        out
    }

    /// Solve min ||X beta - y||_2 via SVD pseudoinverse.
    pub fn solve_ols(&self, y: &[f64], tol_scale: f64) -> Vec<f64> {
        let m = self.u.rows;
        let n = self.v.rows;
        let r = self.rank(tol_scale);
        let mut uty = vec![0.0; r];
        for k in 0..r {
            let mut sum = 0.0;
            for i in 0..m {
                sum += self.u.get(i, k) * y[i];
            }
            uty[k] = sum / self.s[k];
        }
        let mut beta = vec![0.0; n];
        for i in 0..n {
            let mut sum = 0.0;
            for k in 0..r {
                sum += self.v.get(i, k) * uty[k];
            }
            beta[i] = sum;
        }
        beta
    }

    /// Hat matrix diagonal h_ii = sum_{k < rank} U_{i,k}^2.
    pub fn leverage(&self, tol_scale: f64) -> Vec<f64> {
        let m = self.u.rows;
        let r = self.rank(tol_scale);
        let mut h = vec![0.0; m];
        for i in 0..m {
            let mut sum = 0.0;
            for k in 0..r {
                let uik = self.u.get(i, k);
                sum += uik * uik;
            }
            h[i] = sum.clamp(0.0, 1.0);
        }
        h
    }
}

/// Core OLS regression solution produced from SVD.
#[derive(Debug, Clone)]
pub struct OlsSolution {
    pub n: usize,
    pub p: usize,
    pub rank: usize,
    pub beta: Vec<f64>,
    pub fitted: Vec<f64>,
    pub residuals: Vec<f64>,
    pub ss_res: f64,
    pub df_res: usize,
    pub ms_res: f64,
    pub leverage: Vec<f64>,
    pub xtx_pinv: Matrix,
}

pub const DEFAULT_RANK_TOL: f64 = 1e-11;

pub fn fit_ols(x: &Matrix, y: &[f64]) -> DoeResult<OlsSolution> {
    if x.rows != y.len() {
        return Err(DoeError::InvalidInput(format!(
            "Design matrix rows ({}) != response length ({})",
            x.rows,
            y.len()
        )));
    }
    if x.rows == 0 {
        return Err(DoeError::InsufficientData("Empty design matrix".into()));
    }
    let svd = Svd::decompose(x);
    let rank = svd.rank(DEFAULT_RANK_TOL);
    let beta = svd.solve_ols(y, DEFAULT_RANK_TOL);
    let fitted = x.mul_vec(&beta)?;
    let mut residuals = Vec::with_capacity(y.len());
    let mut ss_res = 0.0;
    for i in 0..y.len() {
        let e = y[i] - fitted[i];
        residuals.push(e);
        ss_res += e * e;
    }
    let df_res = x.rows.saturating_sub(rank);
    let ms_res = if df_res > 0 { ss_res / df_res as f64 } else { f64::NAN };
    let leverage = svd.leverage(DEFAULT_RANK_TOL);
    let xtx_pinv = svd.xtx_pinv(DEFAULT_RANK_TOL);

    Ok(OlsSolution {
        n: x.rows,
        p: x.cols,
        rank,
        beta,
        fitted,
        residuals,
        ss_res,
        df_res,
        ms_res,
        leverage,
        xtx_pinv,
    })
}

/// Detect exact column aliasing in column order using Modified Gram-Schmidt with reorthogonalization.
/// Returns `(independent_col_indices, aliases)` where each alias entry is
/// `(aliased_col_index, Vec<(independent_col_index, coefficient)>)`.
pub fn detect_column_aliases(x: &Matrix, tol: f64) -> (Vec<usize>, Vec<(usize, Vec<(usize, f64)>)>) {
    let m = x.rows;
    let p = x.cols;
    let mut indep_cols: Vec<usize> = Vec::new();
    let mut q_basis: Vec<Vec<f64>> = Vec::new();
    let mut aliases: Vec<(usize, Vec<(usize, f64)>)> = Vec::new();

    for j in 0..p {
        let col = x.col(j);
        let col_norm = dot(&col, &col).sqrt();
        if col_norm <= tol {
            aliases.push((j, Vec::new()));
            continue;
        }
        let mut r = col.clone();
        // Two passes of Modified Gram-Schmidt for numerical stability
        for _ in 0..2 {
            for q in &q_basis {
                let proj = dot(&r, q);
                for i in 0..m {
                    r[i] -= proj * q[i];
                }
            }
        }
        let r_norm = dot(&r, &r).sqrt();
        if r_norm <= tol * col_norm.max(1.0) {
            // Column j lies in span(indep_cols); solve exact linear combination via SVD
            if indep_cols.is_empty() {
                aliases.push((j, Vec::new()));
            } else {
                let x_indep = x.select_cols(&indep_cols);
                let svd = Svd::decompose(&x_indep);
                let coeffs = svd.solve_ols(&col, DEFAULT_RANK_TOL);
                let combo: Vec<(usize, f64)> = indep_cols
                    .iter()
                    .zip(coeffs.iter())
                    .filter(|(_, &c)| c.abs() > 1e-6)
                    .map(|(&idx, &c)| (idx, c))
                    .collect();
                aliases.push((j, combo));
            }
        } else {
            let q_new: Vec<f64> = r.into_iter().map(|v| v / r_norm).collect();
            indep_cols.push(j);
            q_basis.push(q_new);
        }
    }

    (indep_cols, aliases)
}

#[inline]
pub fn dot(a: &[f64], b: &[f64]) -> f64 {
    a.iter().zip(b.iter()).map(|(x, y)| x * y).sum()
}

pub fn mean(xs: &[f64]) -> f64 {
    if xs.is_empty() {
        return f64::NAN;
    }
    xs.iter().sum::<f64>() / xs.len() as f64
}

pub fn variance_sample(xs: &[f64]) -> f64 {
    if xs.len() < 2 {
        return f64::NAN;
    }
    let m = mean(xs);
    let ss: f64 = xs.iter().map(|&x| (x - m) * (x - m)).sum();
    ss / (xs.len() - 1) as f64
}

/// Exact correlation matrix among columns of `x` (skipping zero-variance columns -> 0).
pub fn correlation_matrix(x: &Matrix) -> Matrix {
    let p = x.cols;
    let m = x.rows;
    let mut out = Matrix::zeros(p, p);
    let cols: Vec<Vec<f64>> = (0..p).map(|j| x.col(j)).collect();
    let means: Vec<f64> = cols.iter().map(|c| mean(c)).collect();
    let norms: Vec<f64> = cols
        .iter()
        .enumerate()
        .map(|(j, c)| {
            let mu = means[j];
            c.iter().map(|&v| (v - mu) * (v - mu)).sum::<f64>().sqrt()
        })
        .collect();

    for i in 0..p {
        for j in i..p {
            let val = if i == j {
                1.0
            } else if norms[i] < 1e-14 || norms[j] < 1e-14 {
                0.0
            } else {
                let mut cov = 0.0;
                for r in 0..m {
                    cov += (cols[i][r] - means[i]) * (cols[j][r] - means[j]);
                }
                (cov / (norms[i] * norms[j])).clamp(-1.0, 1.0)
            };
            out.set(i, j, val);
            out.set(j, i, val);
        }
    }
    out
}

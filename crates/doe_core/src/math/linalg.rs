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
const QR_COND_TOL: f64 = 1e-9;

/// In-place column-major Householder QR factorization of an `m x p` matrix (`m >= p > 0`)
/// with simultaneous orthogonal transformation `qty = Q^T y`.
struct HouseholderQr {
    m: usize,
    p: usize,
    /// Column-major storage of length `m * p`; upper triangle `col_data[j * m + i]` (`i <= j`) holds `R[i, j]`.
    col_data: Vec<f64>,
    /// Orthogonal transform `Q^T y` of length `m`.
    qty: Vec<f64>,
    /// Minimum `|R[i, i]|` over `i in 0..p`.
    r_min: f64,
    /// Maximum `|R[i, i]|` over `i in 0..p`.
    r_max: f64,
}

impl HouseholderQr {
    fn from_matrix(x: &Matrix, y: &[f64]) -> Self {
        let m = x.rows;
        let p = x.cols;
        let mut col_data = vec![0.0_f64; m * p];
        for i in 0..m {
            let row = &x.data[i * p..(i + 1) * p];
            for j in 0..p {
                col_data[j * m + i] = row[j];
            }
        }
        Self::factor_in_place(col_data, m, p, y)
    }

    fn from_matrix_cols(x: &Matrix, cols: &[usize], y: &[f64]) -> Self {
        let m = x.rows;
        let p = cols.len();
        let x_cols = x.cols;
        let mut col_data = vec![0.0_f64; m * p];
        for i in 0..m {
            let row = &x.data[i * x_cols..(i + 1) * x_cols];
            for (new_j, &old_j) in cols.iter().enumerate() {
                col_data[new_j * m + i] = row[old_j];
            }
        }
        Self::factor_in_place(col_data, m, p, y)
    }

    fn factor_in_place(mut col_data: Vec<f64>, m: usize, p: usize, y: &[f64]) -> Self {
        let mut qty = y.to_vec();

        for k in 0..p {
            let (left, right) = col_data.split_at_mut((k + 1) * m);
            let col_k = &mut left[k * m..];

            let x0 = col_k[k];
            let mut sigma = 0.0_f64;
            for &v in &col_k[k + 1..m] {
                sigma += v * v;
            }
            if sigma == 0.0 {
                // Already zero below diagonal; H_k = I and R[k, k] = x0.
                continue;
            }

            let norm = x0.hypot(sigma.sqrt());
            if norm == 0.0 || !norm.is_finite() {
                continue;
            }

            let alpha = if x0 >= 0.0 { -norm } else { norm };
            let v0 = x0 - alpha;
            let v_norm_sq = v0 * v0 + sigma;
            if v_norm_sq == 0.0 || !v_norm_sq.is_finite() {
                continue;
            }
            let tau = 2.0 / v_norm_sq;
            col_k[k] = alpha;

            let v_tail = &col_k[k + 1..m];

            // Apply H_k = I - tau * v * v^T to remaining columns j = k+1..p
            for col_j in right.chunks_exact_mut(m) {
                let mut d = v0 * col_j[k];
                for (&vi, &aj) in v_tail.iter().zip(col_j[k + 1..m].iter()) {
                    d += vi * aj;
                }
                let s = tau * d;
                col_j[k] -= s * v0;
                for (&vi, aj) in v_tail.iter().zip(col_j[k + 1..m].iter_mut()) {
                    *aj -= s * vi;
                }
            }

            // Apply H_k to qty
            let mut d = v0 * qty[k];
            for (&vi, &yi) in v_tail.iter().zip(qty[k + 1..m].iter()) {
                d += vi * yi;
            }
            let s = tau * d;
            qty[k] -= s * v0;
            for (&vi, yi) in v_tail.iter().zip(qty[k + 1..m].iter_mut()) {
                *yi -= s * vi;
            }
        }

        let mut r_min = f64::INFINITY;
        let mut r_max = 0.0_f64;
        for i in 0..p {
            let d = col_data[i * m + i].abs();
            if !d.is_finite() {
                r_min = 0.0;
                r_max = 0.0;
                break;
            }
            if d < r_min {
                r_min = d;
            }
            if d > r_max {
                r_max = d;
            }
        }

        Self {
            m,
            p,
            col_data,
            qty,
            r_min,
            r_max,
        }
    }

    #[inline]
    fn is_well_conditioned(&self) -> bool {
        self.r_max.is_finite()
            && self.r_min.is_finite()
            && self.r_max > 0.0
            && self.r_min > QR_COND_TOL * self.r_max
    }

    /// Build a complete `OlsSolution` from a well-conditioned Householder QR factorization.
    /// Returns `None` if numerical conditioning safeguards indicate SVD fallback should be used.
    fn try_build_solution(&self, x: &Matrix, y: &[f64]) -> Option<OlsSolution> {
        let m = self.m;
        let p = self.p;

        // 1. Solve R * beta = qty[0..p] by column-oriented back-substitution
        let mut beta = self.qty[..p].to_vec();
        for j in (0..p).rev() {
            let col_j = &self.col_data[j * m..j * m + j + 1];
            let bj = beta[j] / col_j[j];
            if !bj.is_finite() {
                return None;
            }
            beta[j] = bj;
            for i in 0..j {
                beta[i] -= col_j[i] * bj;
            }
        }

        // 2. Compute upper-triangular R^-1 (row-major p x p) by solving R^-1 * R = I
        let mut r_frob_sq = 0.0_f64;
        for j in 0..p {
            let col_j = &self.col_data[j * m..j * m + j + 1];
            for &val in col_j {
                r_frob_sq += val * val;
            }
        }

        let mut r_inv = vec![0.0_f64; p * p];
        let mut r_inv_frob_sq = 0.0_f64;
        for i in 0..p {
            let row_i = &mut r_inv[i * p..(i + 1) * p];
            let inv_diag = 1.0 / self.col_data[i * m + i];
            if !inv_diag.is_finite() {
                return None;
            }
            row_i[i] = inv_diag;
            r_inv_frob_sq += inv_diag * inv_diag;
            for j in (i + 1)..p {
                let col_j = &self.col_data[j * m..j * m + j + 1];
                let mut sum = 0.0_f64;
                for k in i..j {
                    sum += row_i[k] * col_j[k];
                }
                let val = -sum / col_j[j];
                if !val.is_finite() {
                    return None;
                }
                row_i[j] = val;
                r_inv_frob_sq += val * val;
            }
        }

        // Verify true 2-norm condition number bound via ||R||_F * ||R^-1||_F so pathological
        // triangular ill-conditioning falls back cleanly to Jacobi SVD.
        let cond_bound = (r_frob_sq * r_inv_frob_sq).sqrt();
        let dim = m.max(p) as f64;
        if !cond_bound.is_finite() || cond_bound * dim * DEFAULT_RANK_TOL >= 0.1 {
            return None;
        }

        // 3. Compute symmetric (X^T X)^-1 = R^-1 * (R^-1)^T
        let mut xtx_pinv = Matrix::zeros(p, p);
        for i in 0..p {
            let row_i = &r_inv[i * p..(i + 1) * p];
            for j in i..p {
                let row_j = &r_inv[j * p..(j + 1) * p];
                let mut sum = 0.0_f64;
                for k in j..p {
                    sum += row_i[k] * row_j[k];
                }
                xtx_pinv.set(i, j, sum);
                xtx_pinv.set(j, i, sum);
            }
        }

        // 4. Compute fitted = X * beta, residuals = y - fitted, ss_res = sum(r_i^2)
        let mut fitted = Vec::with_capacity(m);
        let mut residuals = Vec::with_capacity(m);
        let mut ss_res = 0.0_f64;
        for i in 0..m {
            let x_row = &x.data[i * p..(i + 1) * p];
            let mut y_hat = 0.0_f64;
            for j in 0..p {
                y_hat += x_row[j] * beta[j];
            }
            let e = y[i] - y_hat;
            fitted.push(y_hat);
            residuals.push(e);
            ss_res += e * e;
        }

        // 5. Compute leverage h_ii = ||X[i, :] * R^-1||_2^2 without materializing Q
        let mut leverage = vec![0.0_f64; m];
        let mut v = vec![0.0_f64; p];
        for i in 0..m {
            v.fill(0.0);
            let x_row = &x.data[i * p..(i + 1) * p];
            for j in 0..p {
                let xij = x_row[j];
                if xij == 0.0 {
                    continue;
                }
                let r_inv_row = &r_inv[j * p..(j + 1) * p];
                for k in j..p {
                    v[k] += xij * r_inv_row[k];
                }
            }
            let h_ii: f64 = v.iter().map(|&val| val * val).sum();
            leverage[i] = h_ii.clamp(0.0, 1.0);
        }

        let rank = p;
        let df_res = m.saturating_sub(rank);
        let ms_res = if df_res > 0 {
            ss_res / df_res as f64
        } else {
            f64::NAN
        };

        Some(OlsSolution {
            n: m,
            p,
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
}

fn fit_ols_svd(x: &Matrix, y: &[f64]) -> DoeResult<OlsSolution> {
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
    if x.rows >= x.cols && x.cols > 0 {
        let qr = HouseholderQr::from_matrix(x, y);
        if qr.is_well_conditioned() {
            if let Some(sol) = qr.try_build_solution(x, y) {
                return Ok(sol);
            }
        }
    }
    fit_ols_svd(x, y)
}

/// Fast OLS residual sum of squares and numerical rank `(ss_res, rank)`.
/// Uses an in-place Householder QR fast-path when `x.rows >= x.cols > 0` and `R` is well-conditioned,
/// computing `ss_res = sum_{i=p}^{n-1} (Q^T y)_i^2` without computing `R^-1`, `beta`, `xtx_pinv`, or `leverage`.
/// Falls back cleanly to `fit_ols` (SVD) for rank-deficient, ill-conditioned, or wide (`rows < cols`) matrices.
pub fn fit_ols_ss_only(x: &Matrix, y: &[f64]) -> DoeResult<(f64, usize)> {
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
    if x.cols == 0 {
        let ss: f64 = y.iter().map(|v| v * v).sum();
        return Ok((ss, 0));
    }
    if x.rows >= x.cols {
        let qr = HouseholderQr::from_matrix(x, y);
        if qr.is_well_conditioned() {
            let ss_res: f64 = qr.qty[x.cols..].iter().map(|&v| v * v).sum();
            if ss_res.is_finite() {
                return Ok((ss_res, x.cols));
            }
        }
    }
    let sol = fit_ols_svd(x, y)?;
    Ok((sol.ss_res, sol.rank))
}

/// Variant of `fit_ols_ss_only` operating directly on selected column indices `cols` of `x`
/// without allocating an intermediate row-major submatrix on the QR fast-path.
pub fn fit_ols_ss_only_cols(x: &Matrix, cols: &[usize], y: &[f64]) -> DoeResult<(f64, usize)> {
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
    let p = cols.len();
    if p == 0 {
        let ss: f64 = y.iter().map(|v| v * v).sum();
        return Ok((ss, 0));
    }
    if x.rows >= p {
        let qr = HouseholderQr::from_matrix_cols(x, cols, y);
        if qr.is_well_conditioned() {
            let ss_res: f64 = qr.qty[p..].iter().map(|&v| v * v).sum();
            if ss_res.is_finite() {
                return Ok((ss_res, p));
            }
        }
    }
    let sub = x.select_cols(cols);
    let sol = fit_ols_svd(&sub, y)?;
    Ok((sol.ss_res, sol.rank))
}

/// Return the linearly independent column indices (original indices from `cols`) in order
/// using the exact same two-pass Modified Gram-Schmidt criterion as `detect_column_aliases`,
/// without computing alias linear-combination formulas.
pub fn independent_subset_columns(x: &Matrix, cols: &[usize], tol: f64) -> Vec<usize> {
    let m = x.rows;
    let mut indep_cols: Vec<usize> = Vec::with_capacity(cols.len());
    let mut q_basis: Vec<Vec<f64>> = Vec::with_capacity(cols.len());

    for &orig_j in cols {
        let col = x.col(orig_j);
        let col_norm = dot(&col, &col).sqrt();
        if col_norm <= tol {
            continue;
        }
        let mut r = col;
        for _ in 0..2 {
            for q in &q_basis {
                let proj = dot(&r, q);
                for i in 0..m {
                    r[i] -= proj * q[i];
                }
            }
        }
        let r_norm = dot(&r, &r).sqrt();
        if r_norm > tol * col_norm.max(1.0) {
            let inv = 1.0 / r_norm;
            for v in &mut r {
                *v *= inv;
            }
            indep_cols.push(orig_j);
            q_basis.push(r);
        }
    }

    indep_cols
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
            // Column j lies in span(indep_cols); solve exact linear combination via QR/SVD OLS
            if indep_cols.is_empty() {
                aliases.push((j, Vec::new()));
            } else {
                let x_indep = x.select_cols(&indep_cols);
                let coeffs = fit_ols(&x_indep, &col)
                    .map(|sol| sol.beta)
                    .unwrap_or_else(|_| Svd::decompose(&x_indep).solve_ols(&col, DEFAULT_RANK_TOL));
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Instant;

    use crate::anova::reduce_model;
    use crate::coding::{build_design_matrix, generate_terms_for_order, is_hierarchical};
    use crate::designs::{generate_ccd, CcdAlpha, CcdConfig};
    use crate::types::{
        AnalysisConfig, DesignTable, FactorDef, ModelOrder, ModelTerm, ResponseDef,
        SelectionCriterion, SelectionMethod,
    };

    fn rel_or_abs_err(a: f64, b: f64) -> f64 {
        (a - b).abs() / a.abs().max(b.abs()).max(1.0)
    }

    fn build_six_factor_half_ccd() -> (DesignTable, Vec<ModelTerm>) {
        let factors = vec![
            FactorDef::numeric("A", "Temp", "C", 100.0, 200.0),
            FactorDef::numeric("B", "Pressure", "bar", 1.0, 5.0),
            FactorDef::numeric("C", "Time", "min", 10.0, 50.0),
            FactorDef::numeric("D", "Catalyst", "%", 0.5, 2.5),
            FactorDef::numeric("E", "Stirring", "rpm", 200.0, 600.0),
            FactorDef::numeric("F", "Flow", "mL/min", 5.0, 25.0),
        ];
        let responses = vec![ResponseDef::new("R1", "Yield", "%")];
        let mut ccd_cfg = CcdConfig::new(factors, responses, CcdAlpha::Rotatable, 6);
        ccd_cfg.half_fraction = true;
        let mut table = generate_ccd(&ccd_cfg).expect("6-factor Half-CCD should generate");
        assert_eq!(table.rows.len(), 50);

        // Deterministic sparse quadratic ground truth + moderate noise:
        // Active terms: A, B, D, AB, A^2, D^2 (with C, E, F and other 2FI/quadratics pure noise)
        for (i, row) in table.rows.iter_mut().enumerate() {
            let coded: Vec<f64> = table
                .factors
                .iter()
                .zip(row.factors.iter())
                .map(|(f, fv)| {
                    let x = fv.as_f64().unwrap();
                    match f.kind {
                        crate::types::FactorType::Numeric { low, high } => {
                            let mid = 0.5 * (low + high);
                            let half = 0.5 * (high - low);
                            (x - mid) / half
                        }
                        _ => 0.0,
                    }
                })
                .collect();
            let (a, b, d) = (coded[0], coded[1], coded[3]);
            // Deterministic pseudo-random noise with zero-ish mean (~std 0.35)
            let noise = 0.45 * ((i as f64 * 1.913 + 0.37).sin())
                + 0.25 * ((i as f64 * 3.731 + 1.11).cos());
            let y = 80.0 + 4.5 * a - 3.2 * b + 2.8 * d + 2.1 * a * b - 1.9 * a * a - 1.5 * d * d
                + noise;
            row.responses[0] = Some(y);
        }

        let quad_terms = generate_terms_for_order(&table.factors, ModelOrder::Quadratic);
        assert_eq!(quad_terms.len(), 27);
        (table, quad_terms)
    }

    fn assert_qr_matches_svd(label: &str, x: &Matrix, y: &[f64]) -> f64 {
        let qr = HouseholderQr::from_matrix(x, y);
        assert!(
            qr.is_well_conditioned(),
            "{}: expected Householder QR fast-path to be well-conditioned (r_min={}, r_max={})",
            label,
            qr.r_min,
            qr.r_max
        );

        let sol_qr = fit_ols(x, y).expect("QR fit_ols should succeed");
        let sol_svd = fit_ols_svd(x, y).expect("SVD fit_ols should succeed");

        assert_eq!(sol_qr.n, sol_svd.n, "{}: n mismatch", label);
        assert_eq!(sol_qr.p, sol_svd.p, "{}: p mismatch", label);
        assert_eq!(sol_qr.rank, sol_svd.rank, "{}: rank mismatch", label);
        assert_eq!(sol_qr.df_res, sol_svd.df_res, "{}: df_res mismatch", label);

        let mut max_err = 0.0_f64;

        for j in 0..sol_qr.p {
            let err = rel_or_abs_err(sol_qr.beta[j], sol_svd.beta[j]);
            max_err = max_err.max(err);
            assert!(
                err < 1e-12,
                "{}: beta[{}] mismatch: qr={} svd={} err={:e}",
                label,
                j,
                sol_qr.beta[j],
                sol_svd.beta[j],
                err
            );
        }

        for i in 0..sol_qr.p {
            for j in 0..sol_qr.p {
                assert_eq!(
                    sol_qr.xtx_pinv.get(i, j),
                    sol_qr.xtx_pinv.get(j, i),
                    "{}: xtx_pinv not symmetric at ({}, {})",
                    label,
                    i,
                    j
                );
                let err = rel_or_abs_err(sol_qr.xtx_pinv.get(i, j), sol_svd.xtx_pinv.get(i, j));
                max_err = max_err.max(err);
                assert!(
                    err < 1e-12,
                    "{}: xtx_pinv[{},{}] mismatch: qr={} svd={} err={:e}",
                    label,
                    i,
                    j,
                    sol_qr.xtx_pinv.get(i, j),
                    sol_svd.xtx_pinv.get(i, j),
                    err
                );
            }
        }

        for i in 0..sol_qr.n {
            let lev_err = rel_or_abs_err(sol_qr.leverage[i], sol_svd.leverage[i]);
            max_err = max_err.max(lev_err);
            assert!(
                lev_err < 1e-12,
                "{}: leverage[{}] mismatch: qr={} svd={} err={:e}",
                label,
                i,
                sol_qr.leverage[i],
                sol_svd.leverage[i],
                lev_err
            );

            let fit_err = rel_or_abs_err(sol_qr.fitted[i], sol_svd.fitted[i]);
            max_err = max_err.max(fit_err);
            assert!(
                fit_err < 1e-12,
                "{}: fitted[{}] mismatch: qr={} svd={} err={:e}",
                label,
                i,
                sol_qr.fitted[i],
                sol_svd.fitted[i],
                fit_err
            );

            let res_err = rel_or_abs_err(sol_qr.residuals[i], sol_svd.residuals[i]);
            max_err = max_err.max(res_err);
            assert!(
                res_err < 1e-12,
                "{}: residuals[{}] mismatch: qr={} svd={} err={:e}",
                label,
                i,
                sol_qr.residuals[i],
                sol_svd.residuals[i],
                res_err
            );
        }

        let ss_err = rel_or_abs_err(sol_qr.ss_res, sol_svd.ss_res);
        max_err = max_err.max(ss_err);
        assert!(
            ss_err < 1e-12,
            "{}: ss_res mismatch: qr={} svd={} err={:e}",
            label,
            sol_qr.ss_res,
            sol_svd.ss_res,
            ss_err
        );

        if sol_qr.df_res > 0 {
            let ms_err = rel_or_abs_err(sol_qr.ms_res, sol_svd.ms_res);
            max_err = max_err.max(ms_err);
            assert!(
                ms_err < 1e-12,
                "{}: ms_res mismatch: qr={} svd={} err={:e}",
                label,
                sol_qr.ms_res,
                sol_svd.ms_res,
                ms_err
            );
        } else {
            assert!(sol_qr.ms_res.is_nan() && sol_svd.ms_res.is_nan());
        }

        max_err
    }

    #[test]
    fn test_qr_fast_path_vs_svd_parity() {
        let mut worst_err = 0.0_f64;

        // 1. Unbalanced non-orthogonal 2-factor quadratic design (24 x 6)
        let mut rows_unbal = Vec::with_capacity(24);
        let mut y_unbal = Vec::with_capacity(24);
        for i in 0..24 {
            let t = i as f64;
            let a = -1.2 + 0.105 * t + 0.15 * (t * 0.7).sin();
            let b = 0.9 * (t * 0.43).cos() - 0.3 * a;
            rows_unbal.push(vec![1.0, a, b, a * b, a * a, b * b]);
            y_unbal.push(
                12.5 + 3.4 * a - 1.8 * b + 0.9 * a * b - 2.2 * a * a + 0.7 * b * b
                    + 0.3 * (t * 1.7).sin(),
            );
        }
        let x_unbal = Matrix::from_rows(&rows_unbal).unwrap();
        worst_err = worst_err.max(assert_qr_matches_svd("unbalanced_quad", &x_unbal, &y_unbal));

        // 2. 6-factor Half-CCD full quadratic design matrix (50 x 28)
        let (table_ccd, quad_terms) = build_six_factor_half_ccd();
        let enc_ccd = build_design_matrix(&table_ccd, &quad_terms, Some(0), false, false).unwrap();
        let y_ccd: Vec<f64> = enc_ccd
            .active_row_indices
            .iter()
            .map(|&idx| table_ccd.rows[idx].responses[0].unwrap())
            .collect();
        worst_err = worst_err.max(assert_qr_matches_svd("six_factor_half_ccd", &enc_ccd.x, &y_ccd));

        // 3. Square saturated 2^4 full factorial (16 x 16)
        let mut rows_sq = Vec::with_capacity(16);
        let mut y_sq = Vec::with_capacity(16);
        for mask in 0..16usize {
            let a = if (mask & 1) != 0 { 1.0 } else { -1.0 };
            let b = if (mask & 2) != 0 { 1.0 } else { -1.0 };
            let c = if (mask & 4) != 0 { 1.0 } else { -1.0 };
            let d = if (mask & 8) != 0 { 1.0 } else { -1.0 };
            rows_sq.push(vec![
                1.0,
                a,
                b,
                c,
                d,
                a * b,
                a * c,
                a * d,
                b * c,
                b * d,
                c * d,
                a * b * c,
                a * b * d,
                a * c * d,
                b * c * d,
                a * b * c * d,
            ]);
            y_sq.push(40.0 + 5.0 * a - 3.0 * c + 4.0 * a * d + 0.5 * (mask as f64));
        }
        let x_sq = Matrix::from_rows(&rows_sq).unwrap();
        worst_err = worst_err.max(assert_qr_matches_svd("square_saturated_2_4", &x_sq, &y_sq));

        // 4. Moderately collinear high-VIF matrix (15 x 4, cond ~ 50)
        let mut rows_coll = Vec::with_capacity(15);
        let mut y_coll = Vec::with_capacity(15);
        for i in 0..15 {
            let x1 = -1.0 + 2.0 * (i as f64) / 14.0;
            let x2 = x1 + 0.02 * ((i as f64 * 2.3).sin());
            let x3 = (i as f64 * 0.9).cos();
            rows_coll.push(vec![1.0, x1, x2, x3]);
            y_coll.push(5.0 + 2.0 * x1 - 1.5 * x2 + 0.8 * x3 + 0.1 * ((i as f64 * 1.3).cos()));
        }
        let x_coll = Matrix::from_rows(&rows_coll).unwrap();
        worst_err = worst_err.max(assert_qr_matches_svd("high_vif_collinear", &x_coll, &y_coll));

        println!("[linalg parity] max relative/abs error across all 4 suites = {:.3e}", worst_err);
        assert!(worst_err < 1e-12, "max QR vs SVD error {:e} >= 1e-12", worst_err);
    }

    #[test]
    fn test_fit_ols_ss_only_full_rank_rank_deficient_and_wide() {
        // 1. Full-rank tall matrix (20 x 5)
        let mut rows_full = Vec::with_capacity(20);
        let mut y_full = Vec::with_capacity(20);
        for i in 0..20 {
            let t = i as f64;
            let a = -1.0 + 2.0 * t / 19.0;
            let b = (t * 0.65).sin();
            rows_full.push(vec![1.0, a, b, a * b, a * a]);
            y_full.push(10.0 + 2.5 * a - 1.4 * b + 0.8 * a * b + 1.2 * a * a + 0.4 * (t * 1.1).cos());
        }
        let x_full = Matrix::from_rows(&rows_full).unwrap();
        let sol_full = fit_ols(&x_full, &y_full).unwrap();
        let (ss_full, rank_full) = fit_ols_ss_only(&x_full, &y_full).unwrap();
        assert_eq!(rank_full, sol_full.rank);
        assert!(rel_or_abs_err(ss_full, sol_full.ss_res) < 1e-12);

        // Verify fit_ols_ss_only_cols matches fit_ols_ss_only on a column subset
        let subset = [0usize, 1, 3, 4];
        let (ss_sub_cols, rank_sub_cols) = fit_ols_ss_only_cols(&x_full, &subset, &y_full).unwrap();
        let (ss_sub_mat, rank_sub_mat) =
            fit_ols_ss_only(&x_full.select_cols(&subset), &y_full).unwrap();
        assert_eq!(rank_sub_cols, rank_sub_mat);
        assert!(rel_or_abs_err(ss_sub_cols, ss_sub_mat) < 1e-12);

        // 2. Zero-column matrix (p == 0)
        let x_empty_cols = Matrix::zeros(y_full.len(), 0);
        let expected_ss_zero: f64 = y_full.iter().map(|v| v * v).sum();
        let (ss_zero, rank_zero) = fit_ols_ss_only(&x_empty_cols, &y_full).unwrap();
        assert_eq!(rank_zero, 0);
        assert!(rel_or_abs_err(ss_zero, expected_ss_zero) < 1e-12);

        // 3. Rank-deficient matrix with exact collinear + zero columns (12 x 5, true rank = 3)
        let mut rows_def = Vec::with_capacity(12);
        let mut y_def = Vec::with_capacity(12);
        for i in 0..12 {
            let a = -1.0 + 2.0 * (i as f64) / 11.0;
            let b = ((i as f64) * 0.8).cos();
            let col_dep = 2.0 * a - 3.0 * b;
            rows_def.push(vec![1.0, a, b, col_dep, 0.0]);
            y_def.push(7.0 + 1.5 * a - 2.0 * b + 0.3 * ((i as f64) * 1.9).sin());
        }
        let x_def = Matrix::from_rows(&rows_def).unwrap();
        assert!(!HouseholderQr::from_matrix(&x_def, &y_def).is_well_conditioned());
        let sol_def = fit_ols(&x_def, &y_def).unwrap();
        let (ss_def, rank_def) = fit_ols_ss_only(&x_def, &y_def).unwrap();
        assert_eq!(rank_def, 3);
        assert_eq!(rank_def, sol_def.rank);
        assert!(rel_or_abs_err(ss_def, sol_def.ss_res) < 1e-12);

        // 4. Near-singular ill-conditioned matrix triggering QR->SVD fallback (r_min <= 1e-9 * r_max)
        let mut rows_ill = Vec::with_capacity(10);
        let mut y_ill = Vec::with_capacity(10);
        for i in 0..10 {
            let a = -1.0 + 2.0 * (i as f64) / 9.0;
            let b = a + 1e-12 * ((i as f64) * 1.7).sin();
            rows_ill.push(vec![1.0, a, b]);
            y_ill.push(3.0 + 4.0 * a + 0.2 * ((i as f64) * 0.9).cos());
        }
        let x_ill = Matrix::from_rows(&rows_ill).unwrap();
        assert!(!HouseholderQr::from_matrix(&x_ill, &y_ill).is_well_conditioned());
        let sol_ill = fit_ols(&x_ill, &y_ill).unwrap();
        let (ss_ill, rank_ill) = fit_ols_ss_only(&x_ill, &y_ill).unwrap();
        assert_eq!(rank_ill, sol_ill.rank);
        assert!(rel_or_abs_err(ss_ill, sol_ill.ss_res) < 1e-12);

        // 5. Wide underdetermined matrix (n = 6 < p = 10)
        let mut rows_wide = Vec::with_capacity(6);
        let mut y_wide = Vec::with_capacity(6);
        for i in 0..6 {
            let t = (i + 1) as f64;
            rows_wide.push((0..10).map(|j| (t * (j as f64 + 0.5)).sin()).collect());
            y_wide.push(5.0 + 2.0 * t);
        }
        let x_wide = Matrix::from_rows(&rows_wide).unwrap();
        let sol_wide = fit_ols(&x_wide, &y_wide).unwrap();
        let (ss_wide, rank_wide) = fit_ols_ss_only(&x_wide, &y_wide).unwrap();
        assert_eq!(rank_wide, sol_wide.rank);
        assert!(rank_wide <= 6);
        assert!(rel_or_abs_err(ss_wide, sol_wide.ss_res) < 1e-12);

        // 6. Error handling parity
        assert!(fit_ols_ss_only(&x_full, &y_full[..5]).is_err());
        assert!(fit_ols_ss_only(&Matrix::zeros(0, 3), &[]).is_err());
    }

    #[test]
    fn test_six_factor_half_ccd_backward_auto_reduction_performance() {
        let (table, quad_terms) = build_six_factor_half_ccd();
        let cfg = AnalysisConfig::new(0, quad_terms.clone());

        let t0 = Instant::now();
        let res = reduce_model(
            &table,
            &cfg,
            &quad_terms,
            SelectionMethod::Backward,
            SelectionCriterion::PValue,
            0.05,
            0.10,
            true,
        )
        .expect("6-factor Half-CCD Backward Auto-Reduction should succeed");
        let elapsed_ms = t0.elapsed().as_secs_f64() * 1000.0;

        // Verify statistical correctness and strict hierarchy preservation
        assert!(is_hierarchical(&res.selected_terms));
        assert!(res.selected_terms.contains(&ModelTerm::main(0))); // A
        assert!(res.selected_terms.contains(&ModelTerm::main(1))); // B
        assert!(res.selected_terms.contains(&ModelTerm::main(3))); // D
        assert!(res.selected_terms.contains(&ModelTerm::interaction2(0, 1))); // AB
        assert!(res.selected_terms.contains(&ModelTerm::quadratic(0))); // A^2
        assert!(res.selected_terms.contains(&ModelTerm::quadratic(3))); // D^2
        assert!(
            res.selected_terms.len() <= 12,
            "Expected sparse reduced model (pruned from 27 terms), got {} terms",
            res.selected_terms.len()
        );
        assert!(
            res.steps.len() >= 15,
            "Expected >= 15 backward pruning steps from 27 terms, got {}",
            res.steps.len()
        );
        assert!(res.report.fit_stats.r_squared > 0.98);

        // Verify final step summary matches full analyze_anova report to < 1e-12
        let last_step = res.steps.last().unwrap();
        assert!(rel_or_abs_err(last_step.r_squared, res.report.fit_stats.r_squared) < 1e-12);
        assert!(
            rel_or_abs_err(last_step.adj_r_squared, res.report.fit_stats.adj_r_squared) < 1e-12
        );
        assert!(rel_or_abs_err(last_step.aicc, res.report.fit_stats.aicc) < 1e-12);
        assert!(rel_or_abs_err(last_step.bic, res.report.fit_stats.bic) < 1e-12);

        // Also sanity-check Backward AICc and Backward BIC on the same 6-factor Half-CCD
        let t_aicc = Instant::now();
        let res_aicc = reduce_model(
            &table,
            &cfg,
            &quad_terms,
            SelectionMethod::Backward,
            SelectionCriterion::AICc,
            0.05,
            0.10,
            true,
        )
        .expect("Backward AICc should succeed");
        let elapsed_aicc_ms = t_aicc.elapsed().as_secs_f64() * 1000.0;
        assert!(is_hierarchical(&res_aicc.selected_terms));
        assert!(res_aicc.selected_terms.contains(&ModelTerm::interaction2(0, 1)));

        let t_bic = Instant::now();
        let res_bic = reduce_model(
            &table,
            &cfg,
            &quad_terms,
            SelectionMethod::Backward,
            SelectionCriterion::BIC,
            0.05,
            0.10,
            true,
        )
        .expect("Backward BIC should succeed");
        let elapsed_bic_ms = t_bic.elapsed().as_secs_f64() * 1000.0;
        assert!(is_hierarchical(&res_bic.selected_terms));
        assert!(res_bic.selected_terms.contains(&ModelTerm::interaction2(0, 1)));

        println!(
            "[6-factor Half-CCD 50x27] Backward PValue: {:.3} ms ({} steps -> {} terms) | Backward AICc: {:.3} ms ({} steps) | Backward BIC: {:.3} ms ({} steps)",
            elapsed_ms,
            res.steps.len(),
            res.selected_terms.len(),
            elapsed_aicc_ms,
            res_aicc.steps.len(),
            elapsed_bic_ms,
            res_bic.steps.len(),
        );

        #[cfg(not(debug_assertions))]
        {
            assert!(
                elapsed_ms < 50.0,
                "6-factor Half-CCD Backward PValue Auto-Reduction took {:.2} ms (target < 50 ms)",
                elapsed_ms
            );
            assert!(
                elapsed_aicc_ms < 50.0,
                "6-factor Half-CCD Backward AICc Auto-Reduction took {:.2} ms (target < 50 ms)",
                elapsed_aicc_ms
            );
            assert!(
                elapsed_bic_ms < 50.0,
                "6-factor Half-CCD Backward BIC Auto-Reduction took {:.2} ms (target < 50 ms)",
                elapsed_bic_ms
            );
        }
        #[cfg(debug_assertions)]
        {
            assert!(
                elapsed_ms < 2000.0,
                "6-factor Half-CCD Backward PValue took {:.2} ms in debug mode",
                elapsed_ms
            );
            assert!(
                elapsed_aicc_ms < 2000.0,
                "6-factor Half-CCD Backward AICc took {:.2} ms in debug mode",
                elapsed_aicc_ms
            );
            assert!(
                elapsed_bic_ms < 2000.0,
                "6-factor Half-CCD Backward BIC took {:.2} ms in debug mode",
                elapsed_bic_ms
            );
        }
    }
}


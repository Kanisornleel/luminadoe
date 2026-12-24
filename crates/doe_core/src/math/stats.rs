use std::f64::consts::{FRAC_1_SQRT_2, PI};

/// Lanczos approximation for ln(Gamma(z)) accurate to ~15 significant digits for z > 0.
pub fn ln_gamma(z: f64) -> f64 {
    const COEFFS: [f64; 9] = [
        0.99999999999980993,
        676.5203681218851,
        -1259.1392167224028,
        771.32342877765313,
        -176.61502916214059,
        12.507343278686905,
        -0.13857109526572012,
        9.9843695780195716e-6,
        1.5056327351493116e-7,
    ];
    if z < 0.5 {
        return PI.ln() - (PI * z).sin().abs().ln() - ln_gamma(1.0 - z);
    }
    let z = z - 1.0;
    let mut x = COEFFS[0];
    for (i, &c) in COEFFS.iter().enumerate().skip(1) {
        x += c / (z + i as f64);
    }
    let t = z + 7.5;
    0.5 * (2.0 * PI).ln() + (z + 0.5) * t.ln() - t + x.ln()
}

pub fn ln_beta(a: f64, b: f64) -> f64 {
    ln_gamma(a) + ln_gamma(b) - ln_gamma(a + b)
}

/// Regularized incomplete beta function I_x(a, b) via modified Lentz continued fraction.
pub fn reg_inc_beta(x: f64, a: f64, b: f64) -> f64 {
    if x <= 0.0 {
        return 0.0;
    }
    if x >= 1.0 {
        return 1.0;
    }
    if a <= 0.0 || b <= 0.0 {
        return f64::NAN;
    }
    let front = (a * x.ln() + b * (1.0 - x).ln() - ln_beta(a, b)).exp();
    if x < (a + 1.0) / (a + b + 2.0) {
        front * betacf(a, b, x) / a
    } else {
        1.0 - front * betacf(b, a, 1.0 - x) / b
    }
}

fn betacf(a: f64, b: f64, x: f64) -> f64 {
    const MAX_ITER: usize = 300;
    const EPS: f64 = 3e-14;
    const FPMIN: f64 = 1e-300;

    let qab = a + b;
    let qap = a + 1.0;
    let qam = a - 1.0;
    let mut c = 1.0;
    let mut d = 1.0 - qab * x / qap;
    if d.abs() < FPMIN {
        d = FPMIN;
    }
    d = 1.0 / d;
    let mut h = d;

    for m in 1..=MAX_ITER {
        let mf = m as f64;
        let m2 = 2.0 * mf;
        let aa = mf * (b - mf) * x / ((qam + m2) * (a + m2));
        d = 1.0 + aa * d;
        if d.abs() < FPMIN {
            d = FPMIN;
        }
        c = 1.0 + aa / c;
        if c.abs() < FPMIN {
            c = FPMIN;
        }
        d = 1.0 / d;
        h *= d * c;

        let aa = -(a + mf) * (qab + mf) * x / ((a + m2) * (qap + m2));
        d = 1.0 + aa * d;
        if d.abs() < FPMIN {
            d = FPMIN;
        }
        c = 1.0 + aa / c;
        if c.abs() < FPMIN {
            c = FPMIN;
        }
        d = 1.0 / d;
        let del = d * c;
        h *= del;
        if (del - 1.0).abs() < EPS {
            break;
        }
    }
    h
}

/// Regularized lower incomplete gamma P(a, x) and upper Q(a, x).
pub fn reg_inc_gamma_p(a: f64, x: f64) -> f64 {
    if x <= 0.0 {
        return 0.0;
    }
    if x < a + 1.0 {
        gser(a, x)
    } else {
        1.0 - gcf(a, x)
    }
}

pub fn reg_inc_gamma_q(a: f64, x: f64) -> f64 {
    if x <= 0.0 {
        return 1.0;
    }
    if x < a + 1.0 {
        1.0 - gser(a, x)
    } else {
        gcf(a, x)
    }
}

fn gser(a: f64, x: f64) -> f64 {
    const MAX_ITER: usize = 300;
    const EPS: f64 = 3e-14;
    let gln = ln_gamma(a);
    let mut ap = a;
    let mut sum = 1.0 / a;
    let mut del = sum;
    for _ in 0..MAX_ITER {
        ap += 1.0;
        del *= x / ap;
        sum += del;
        if del.abs() < sum.abs() * EPS {
            break;
        }
    }
    sum * (-x + a * x.ln() - gln).exp()
}

fn gcf(a: f64, x: f64) -> f64 {
    const MAX_ITER: usize = 300;
    const EPS: f64 = 3e-14;
    const FPMIN: f64 = 1e-300;
    let gln = ln_gamma(a);
    let mut b = x + 1.0 - a;
    let mut c = 1.0 / FPMIN;
    let mut d = 1.0 / b;
    let mut h = d;
    for i in 1..=MAX_ITER {
        let ifl = i as f64;
        let an = -ifl * (ifl - a);
        b += 2.0;
        d = an * d + b;
        if d.abs() < FPMIN {
            d = FPMIN;
        }
        c = b + an / c;
        if c.abs() < FPMIN {
            c = FPMIN;
        }
        d = 1.0 / d;
        let del = d * c;
        h *= del;
        if (del - 1.0).abs() < EPS {
            break;
        }
    }
    (-x + a * x.ln() - gln).exp() * h
}

/// Complementary error function erfc(x) via Cody's rational Chebyshev approximation (accurate to ~15 digits).
pub fn erfc(x: f64) -> f64 {
    let abs_x = x.abs();
    let res = if abs_x < 0.46875 {
        let z = abs_x * abs_x;
        let num = (((1.85777706184603153e-01 * z + 3.16112374387056560e00) * z
            + 1.13864154151050156e02)
            * z
            + 3.77485237685302021e02)
            * z
            + 3.20937758913846947e03;
        let den = (((1.0 * z + 2.36012909523441209e01) * z + 2.44024637934444173e02) * z
            + 1.28261652607737228e03)
            * z
            + 2.84423683343917062e03;
        let erf_val = abs_x * num / den;
        1.0 - erf_val
    } else if abs_x < 4.0 {
        let z = abs_x;
        let num = (((((((2.15311535474403846e-08 * z + 5.64188496988670089e-01) * z
            + 8.88314979438837594e00)
            * z
            + 6.61191906371416295e01)
            * z
            + 2.98635138197400131e02)
            * z
            + 8.81952221241769090e02)
            * z
            + 1.71204761263407058e03)
            * z
            + 2.05107837782607147e03)
            * z
            + 1.23033935479799725e03;
        let den = (((((((1.0 * z + 1.57449261107098347e01) * z + 1.17693950891312499e02) * z
            + 5.37181101862009858e02)
            * z
            + 1.62138957456669019e03)
            * z
            + 3.29079923573345963e03)
            * z
            + 4.36261909014324716e03)
            * z
            + 3.43936767414372164e03)
            * z
            + 1.23033935480374942e03;
        (-z * z).exp() * (num / den)
    } else if abs_x < 26.5 {
        let z = 1.0 / (abs_x * abs_x);
        let num = ((((1.63153871373020978e-02 * z + 3.05326634961232344e-01) * z
            + 3.60344899949804439e-01)
            * z
            + 1.25781726111229246e-01)
            * z
            + 1.60837851487422766e-02)
            * z
            + 6.58749161529837803e-04;
        let den = ((((1.0 * z + 2.56852019228982242e00) * z + 1.87295284992346047e00) * z
            + 5.27905102951428412e-01)
            * z
            + 6.05183413124413191e-02)
            * z
            + 2.33520497626869185e-03;
        let frac = 1.0 / PI.sqrt() - z * (num / den);
        (-abs_x * abs_x).exp() * frac / abs_x
    } else {
        0.0
    };
    if x < 0.0 {
        2.0 - res
    } else {
        res
    }
}

pub fn norm_pdf(z: f64) -> f64 {
    (-0.5 * z * z).exp() / (2.0 * PI).sqrt()
}

pub fn norm_cdf(z: f64) -> f64 {
    0.5 * erfc(-z * FRAC_1_SQRT_2)
}

/// Inverse standard normal CDF (Acklam's rational approximation + 1 Halley polish -> ~15 digits).
pub fn norm_inv(p: f64) -> f64 {
    if p <= 0.0 {
        return f64::NEG_INFINITY;
    }
    if p >= 1.0 {
        return f64::INFINITY;
    }
    if (p - 0.5).abs() < 1e-16 {
        return 0.0;
    }

    const A: [f64; 6] = [
        -3.969683028665376e01,
        2.209460984245205e02,
        -2.759285104469687e02,
        1.383577518672690e02,
        -3.066479806614716e01,
        2.506628277459239e00,
    ];
    const B: [f64; 5] = [
        -5.447609879822406e01,
        1.615858368580409e02,
        -1.556989798598866e02,
        6.680131188771972e01,
        -1.328068155288572e01,
    ];
    const C: [f64; 6] = [
        -7.784894002430293e-03,
        -3.223964580411365e-01,
        -2.400758277161838e00,
        -2.549732539343734e00,
        4.374664141464968e00,
        2.938163982698783e00,
    ];
    const D: [f64; 4] = [
        7.784695709041462e-03,
        3.224671290700398e-01,
        2.445134137142996e00,
        3.754408661907416e00,
    ];
    const P_LOW: f64 = 0.02425;
    const P_HIGH: f64 = 1.0 - P_LOW;

    let mut x = if p < P_LOW {
        let q = (-2.0 * p.ln()).sqrt();
        (((((C[0] * q + C[1]) * q + C[2]) * q + C[3]) * q + C[4]) * q + C[5])
            / ((((D[0] * q + D[1]) * q + D[2]) * q + D[3]) * q + 1.0)
    } else if p <= P_HIGH {
        let q = p - 0.5;
        let r = q * q;
        (((((A[0] * r + A[1]) * r + A[2]) * r + A[3]) * r + A[4]) * r + A[5]) * q
            / (((((B[0] * r + B[1]) * r + B[2]) * r + B[3]) * r + B[4]) * r + 1.0)
    } else {
        let q = (-2.0 * (1.0 - p).ln()).sqrt();
        -(((((C[0] * q + C[1]) * q + C[2]) * q + C[3]) * q + C[4]) * q + C[5])
            / ((((D[0] * q + D[1]) * q + D[2]) * q + D[3]) * q + 1.0)
    };

    // One Halley refinement step for full f64 accuracy
    let err = norm_cdf(x) - p;
    let u = err / norm_pdf(x);
    x -= u / (1.0 + 0.5 * x * u);
    x
}

/// Student's t CDF P(T <= t) for df > 0.
pub fn t_cdf(t: f64, df: f64) -> f64 {
    if df <= 0.0 {
        return f64::NAN;
    }
    if t == 0.0 {
        return 0.5;
    }
    let x = df / (df + t * t);
    let ib = reg_inc_beta(x, 0.5 * df, 0.5);
    if t > 0.0 {
        1.0 - 0.5 * ib
    } else {
        0.5 * ib
    }
}

/// Exact two-tailed p-value P(|T| >= |t|) without tail cancellation.
pub fn t_two_tailed_p(t: f64, df: f64) -> f64 {
    if df <= 0.0 || !t.is_finite() {
        return f64::NAN;
    }
    let x = df / (df + t * t);
    reg_inc_beta(x, 0.5 * df, 0.5).clamp(0.0, 1.0)
}

/// Inverse Student's t CDF via safeguarded bisection/secant.
pub fn t_inv(p: f64, df: f64) -> f64 {
    if p <= 0.0 {
        return f64::NEG_INFINITY;
    }
    if p >= 1.0 {
        return f64::INFINITY;
    }
    if (p - 0.5).abs() < 1e-15 {
        return 0.0;
    }
    if p < 0.5 {
        return -t_inv(1.0 - p, df);
    }
    // Bracket above normal quantile
    let mut lo = norm_inv(p).max(0.0);
    let mut hi = (lo + 1.0).max(2.0);
    while t_cdf(hi, df) < p && hi < 1e12 {
        lo = hi;
        hi *= 2.0;
    }
    for _ in 0..100 {
        let mid = 0.5 * (lo + hi);
        let c = t_cdf(mid, df);
        if (c - p).abs() < 1e-13 || (hi - lo) <= 1e-13 * mid.abs().max(1.0) {
            return mid;
        }
        if c < p {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    0.5 * (lo + hi)
}

/// F-distribution CDF P(F <= f) for d1, d2 > 0.
pub fn f_cdf(f: f64, d1: f64, d2: f64) -> f64 {
    if d1 <= 0.0 || d2 <= 0.0 {
        return f64::NAN;
    }
    if f <= 0.0 {
        return 0.0;
    }
    let x = (d1 * f) / (d1 * f + d2);
    reg_inc_beta(x, 0.5 * d1, 0.5 * d2)
}

/// Exact F-distribution survival function P(F >= f) (right-tail p-value) without cancellation.
pub fn f_sf(f: f64, d1: f64, d2: f64) -> f64 {
    if d1 <= 0.0 || d2 <= 0.0 {
        return f64::NAN;
    }
    if f <= 0.0 {
        return 1.0;
    }
    if !f.is_finite() {
        return 0.0;
    }
    let x = d2 / (d1 * f + d2);
    reg_inc_beta(x, 0.5 * d2, 0.5 * d1).clamp(0.0, 1.0)
}

/// Inverse F-distribution CDF.
pub fn f_inv(p: f64, d1: f64, d2: f64) -> f64 {
    if p <= 0.0 {
        return 0.0;
    }
    if p >= 1.0 {
        return f64::INFINITY;
    }
    let mut lo = 0.0;
    let mut hi = 1.0;
    while f_cdf(hi, d1, d2) < p && hi < 1e15 {
        lo = hi;
        hi *= 2.0;
    }
    for _ in 0..100 {
        let mid = 0.5 * (lo + hi);
        let c = f_cdf(mid, d1, d2);
        if (c - p).abs() < 1e-13 || (hi - lo) <= 1e-13 * mid.max(1.0) {
            return mid;
        }
        if c < p {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    0.5 * (lo + hi)
}

pub fn chi2_cdf(x: f64, df: f64) -> f64 {
    if df <= 0.0 {
        return f64::NAN;
    }
    if x <= 0.0 {
        return 0.0;
    }
    reg_inc_gamma_p(0.5 * df, 0.5 * x)
}

pub fn chi2_sf(x: f64, df: f64) -> f64 {
    if df <= 0.0 {
        return f64::NAN;
    }
    if x <= 0.0 {
        return 1.0;
    }
    reg_inc_gamma_q(0.5 * df, 0.5 * x)
}

pub fn chi2_inv(p: f64, df: f64) -> f64 {
    if p <= 0.0 {
        return 0.0;
    }
    if p >= 1.0 {
        return f64::INFINITY;
    }
    let mut lo = 0.0;
    let mut hi = df.max(1.0);
    while chi2_cdf(hi, df) < p && hi < 1e15 {
        lo = hi;
        hi *= 2.0;
    }
    for _ in 0..100 {
        let mid = 0.5 * (lo + hi);
        let c = chi2_cdf(mid, df);
        if (c - p).abs() < 1e-13 || (hi - lo) <= 1e-13 * mid.max(1.0) {
            return mid;
        }
        if c < p {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    0.5 * (lo + hi)
}

/// Noncentral F CDF P(F(d1, d2, ncp) <= f) via mode-centered Poisson series.
/// Safe against overflow even for large noncentrality parameters (ncp > 1000).
pub fn noncentral_f_cdf(f: f64, d1: f64, d2: f64, ncp: f64) -> f64 {
    if d1 <= 0.0 || d2 <= 0.0 || ncp < 0.0 {
        return f64::NAN;
    }
    if f <= 0.0 {
        return 0.0;
    }
    if ncp == 0.0 {
        return f_cdf(f, d1, d2);
    }
    let x = (d1 * f) / (d1 * f + d2);
    let half_lambda = 0.5 * ncp;
    let k0 = half_lambda.floor() as i64;
    let a0 = 0.5 * d1 + k0 as f64;
    let b = 0.5 * d2;

    // Poisson weight at mode k0 using log-space to avoid underflow
    let ln_w0 = -half_lambda + (k0 as f64) * half_lambda.ln() - ln_gamma(k0 as f64 + 1.0);
    let w0 = ln_w0.exp();
    let ib0 = reg_inc_beta(x, a0, b);
    let mut total = w0 * ib0;

    // Sum upward from k0 + 1
    let mut w = w0;
    let mut k = k0;
    for _ in 0..10_000 {
        k += 1;
        w *= half_lambda / (k as f64);
        let term = w * reg_inc_beta(x, 0.5 * d1 + k as f64, b);
        total += term;
        if w < 1e-15 && term < 1e-15 {
            break;
        }
    }

    // Sum downward from k0 - 1 down to 0
    w = w0;
    k = k0;
    while k > 0 {
        w *= (k as f64) / half_lambda;
        k -= 1;
        let term = w * reg_inc_beta(x, 0.5 * d1 + k as f64, b);
        total += term;
        if w < 1e-15 && term < 1e-15 {
            break;
        }
    }

    total.clamp(0.0, 1.0)
}

/// Statistical Power = P(F(d1, d2, ncp) >= F_crit) = 1 - noncentral_f_cdf.
pub fn noncentral_f_sf(f: f64, d1: f64, d2: f64, ncp: f64) -> f64 {
    (1.0 - noncentral_f_cdf(f, d1, d2, ncp)).clamp(0.0, 1.0)
}

/// 32-point Gauss-Legendre nodes and weights on [-1, 1] (symmetric half: positive nodes).
const GL32_X: [f64; 16] = [
    0.048307665687738316,
    0.14447196158279649,
    0.23928736225213707,
    0.33186860228212765,
    0.42135127613063535,
    0.50689990893222939,
    0.58771575724076233,
    0.66304426693021520,
    0.73218211874028968,
    0.79448379596794241,
    0.84936761373256997,
    0.89632115576605212,
    0.93490607593773969,
    0.96476225558750643,
    0.98561151154526834,
    0.99726386184948156,
];

const GL32_W: [f64; 16] = [
    0.096540088514727801,
    0.095638720079274859,
    0.093844399080804565,
    0.091173878695763885,
    0.087652093004403811,
    0.083311924226946755,
    0.078193895787070306,
    0.072345794108848506,
    0.065822222776361847,
    0.058684093478535547,
    0.050998059262376176,
    0.042835898022226680,
    0.034273862913021433,
    0.025392065309262059,
    0.016274394730905671,
    0.0070186100094700966,
];

fn range_normal_cdf(w: f64, k: usize) -> f64 {
    if w <= 0.0 {
        return 0.0;
    }
    if k <= 1 {
        return 1.0;
    }
    // Integrate k * phi(z) * (Phi(z + w) - Phi(z))^(k-1) over z in [-9, 9]
    // Using two sub-intervals [-9, 0] and [0, 9] with 32-pt GL each (64 pts total) for extra precision.
    let kf = k as f64;
    let km1 = (k - 1) as i32;
    let eval_interval = |a: f64, b: f64| -> f64 {
        let mid = 0.5 * (a + b);
        let half = 0.5 * (b - a);
        let mut s = 0.0;
        for i in 0..16 {
            let dx = half * GL32_X[i];
            for &z in &[mid - dx, mid + dx] {
                let diff = (norm_cdf(z + w) - norm_cdf(z)).max(0.0);
                if diff > 0.0 {
                    s += GL32_W[i] * norm_pdf(z) * diff.powi(km1);
                }
            }
        }
        half * s
    };
    (kf * (eval_interval(-9.0, 0.0) + eval_interval(0.0, 9.0))).clamp(0.0, 1.0)
}

/// Studentized Range CDF P(Q(k, df) <= q) for Tukey HSD exact p-values and critical values.
pub fn studentized_range_cdf(q: f64, k: usize, df: f64) -> f64 {
    if q <= 0.0 {
        return 0.0;
    }
    if k <= 1 {
        return 1.0;
    }
    if !df.is_finite() || df > 5000.0 {
        return range_normal_cdf(q, k);
    }
    if df <= 0.0 {
        return f64::NAN;
    }

    // Integrate over chi_df variable x = sqrt(df) * s, density:
    // f(x) = exp((1 - df/2)*ln(2) - ln_gamma(df/2) + (df - 1)*ln(x) - x^2/2)
    let half_df = 0.5 * df;
    let ln_const = (1.0 - half_df) * 2.0_f64.ln() - ln_gamma(half_df);
    let mode = (df - 1.0).max(0.0).sqrt();
    let a = (mode - 8.5).max(0.0);
    let b = mode + 8.5;
    let inv_sqrt_df = 1.0 / df.sqrt();

    let eval_interval = |lo: f64, hi: f64| -> f64 {
        let mid = 0.5 * (lo + hi);
        let half = 0.5 * (hi - lo);
        let mut sum = 0.0;
        for i in 0..16 {
            let dx = half * GL32_X[i];
            for &x in &[mid - dx, mid + dx] {
                if x <= 0.0 {
                    continue;
                }
                let ln_fx = ln_const + (df - 1.0) * x.ln() - 0.5 * x * x;
                if ln_fx > -60.0 {
                    let s = x * inv_sqrt_df;
                    sum += GL32_W[i] * ln_fx.exp() * range_normal_cdf(q * s, k);
                }
            }
        }
        half * sum
    };

    // Split at mode for high accuracy near the peak (and near 0 for small df)
    let total = if a < mode && mode < b {
        eval_interval(a, mode) + eval_interval(mode, b)
    } else {
        eval_interval(a, b)
    };
    total.clamp(0.0, 1.0)
}

/// Studentized Range right-tail p-value P(Q(k, df) >= q) for Tukey HSD.
pub fn studentized_range_sf(q: f64, k: usize, df: f64) -> f64 {
    (1.0 - studentized_range_cdf(q, k, df)).clamp(0.0, 1.0)
}

/// Critical value q_{1-alpha}(k, df) for Tukey HSD via bisection.
pub fn studentized_range_inv(p: f64, k: usize, df: f64) -> f64 {
    if p <= 0.0 {
        return 0.0;
    }
    if p >= 1.0 {
        return f64::INFINITY;
    }
    let mut lo = 0.0;
    let mut hi = 4.0;
    while studentized_range_cdf(hi, k, df) < p && hi < 500.0 {
        lo = hi;
        hi *= 1.8;
    }
    for _ in 0..60 {
        let mid = 0.5 * (lo + hi);
        let c = studentized_range_cdf(mid, k, df);
        if (c - p).abs() < 1e-8 || (hi - lo) < 1e-8 {
            return mid;
        }
        if c < p {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    0.5 * (lo + hi)
}

/// Two-sided normal Tolerance Interval factor k_TI (Howe's approximation, used in regression TI).
/// `effective_n` = 1 / (x0^T (X^T X)^+ x0), `df` = residual df, `proportion` = P (e.g. 0.99), `confidence` = 1 - alpha (e.g. 0.95).
pub fn regression_tolerance_factor(effective_n: f64, df: f64, proportion: f64, confidence: f64) -> f64 {
    if effective_n <= 0.0 || df <= 0.0 {
        return f64::NAN;
    }
    let z_p = norm_inv(0.5 * (1.0 + proportion));
    let u = z_p * (1.0 + 1.0 / effective_n).sqrt();
    let chi2_low = chi2_inv(1.0 - confidence, df);
    let v = (df / chi2_low).sqrt();
    u * v
}

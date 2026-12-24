/// Brent's 1D minimization on [a, b] (golden section + parabolic interpolation).
pub fn brent_minimize<F: Fn(f64) -> f64>(f: F, mut a: f64, mut b: f64, tol: f64, max_iter: usize) -> (f64, f64) {
    const CGOLD: f64 = 0.3819660112501051; // (3 - sqrt(5)) / 2
    const ZEPS: f64 = 1e-12;

    if a > b {
        std::mem::swap(&mut a, &mut b);
    }
    let mut x = a + CGOLD * (b - a);
    let mut w = x;
    let mut v = x;
    let mut fx = f(x);
    let mut fw = fx;
    let mut fv = fx;
    let mut d: f64 = 0.0;
    let mut e: f64 = 0.0;

    for _ in 0..max_iter {
        let xm = 0.5 * (a + b);
        let tol1 = tol * x.abs() + ZEPS;
        let tol2 = 2.0 * tol1;
        if (x - xm).abs() <= tol2 - 0.5 * (b - a) {
            break;
        }
        let mut use_golden = true;
        if e.abs() > tol1 {
            let r = (x - w) * (fx - fv);
            let mut q = (x - v) * (fx - fw);
            let mut p = (x - v) * q - (x - w) * r;
            q = 2.0 * (q - r);
            if q > 0.0 {
                p = -p;
            }
            q = q.abs();
            let etemp = e;
            e = d;
            if p.abs() < (0.5 * q * etemp).abs() && p > q * (a - x) && p < q * (b - x) {
                d = p / q;
                let u = x + d;
                if (u - a) < tol2 || (b - u) < tol2 {
                    d = if xm >= x { tol1 } else { -tol1 };
                }
                use_golden = false;
            }
        }
        if use_golden {
            e = if x >= xm { a - x } else { b - x };
            d = CGOLD * e;
        }
        let u = if d.abs() >= tol1 {
            x + d
        } else if d > 0.0 {
            x + tol1
        } else {
            x - tol1
        };
        let fu = f(u);
        if fu <= fx {
            if u >= x {
                a = x;
            } else {
                b = x;
            }
            v = w;
            fv = fw;
            w = x;
            fw = fx;
            x = u;
            fx = fu;
        } else {
            if u < x {
                a = u;
            } else {
                b = u;
            }
            if fu <= fw || w == x {
                v = w;
                fv = fw;
                w = u;
                fw = fu;
            } else if fu <= fv || v == x || v == w {
                v = u;
                fv = fu;
            }
        }
    }
    (x, fx)
}

/// Bounded Nelder-Mead simplex minimization over box [lower, upper].
pub fn nelder_mead_bounded<F: Fn(&[f64]) -> f64>(
    f: &F,
    x0: &[f64],
    lower: &[f64],
    upper: &[f64],
    max_iter: usize,
    tol: f64,
) -> (Vec<f64>, f64) {
    let d = x0.len();
    if d == 0 {
        return (Vec::new(), f(&[]));
    }

    let clamp = |pt: &mut [f64]| {
        for i in 0..d {
            pt[i] = pt[i].clamp(lower[i], upper[i]);
        }
    };

    let mut base = x0.to_vec();
    clamp(&mut base);
    let mut simplex: Vec<(Vec<f64>, f64)> = Vec::with_capacity(d + 1);
    let f0 = f(&base);
    simplex.push((base.clone(), f0));

    for i in 0..d {
        let mut pt = base.clone();
        let span = (upper[i] - lower[i]).max(1e-6);
        let step = 0.15 * span;
        pt[i] = if pt[i] + step <= upper[i] {
            pt[i] + step
        } else {
            (pt[i] - step).max(lower[i])
        };
        let fv = f(&pt);
        simplex.push((pt, fv));
    }

    let alpha = 1.0;
    let gamma = 2.0;
    let rho = 0.5;
    let sigma = 0.5;

    for _ in 0..max_iter {
        simplex.sort_by(|a, b| a.1.partial_cmp(&b.1).unwrap_or(std::cmp::Ordering::Equal));
        let f_best = simplex[0].1;
        let f_worst = simplex[d].1;
        let max_dist = (1..=d)
            .map(|k| {
                simplex[k]
                    .0
                    .iter()
                    .zip(simplex[0].0.iter())
                    .map(|(a, b)| (a - b).abs())
                    .fold(0.0_f64, f64::max)
            })
            .fold(0.0_f64, f64::max);
        if (f_worst - f_best).abs() < tol && max_dist < tol {
            break;
        }

        // Centroid of best d points
        let mut centroid = vec![0.0; d];
        for k in 0..d {
            for j in 0..d {
                centroid[j] += simplex[k].0[j];
            }
        }
        for j in 0..d {
            centroid[j] /= d as f64;
        }

        // Reflection
        let mut xr = vec![0.0; d];
        for j in 0..d {
            xr[j] = centroid[j] + alpha * (centroid[j] - simplex[d].0[j]);
        }
        clamp(&mut xr);
        let fr = f(&xr);

        if fr < simplex[d - 1].1 && fr >= simplex[0].1 {
            simplex[d] = (xr, fr);
            continue;
        }
        if fr < simplex[0].1 {
            let mut xe = vec![0.0; d];
            for j in 0..d {
                xe[j] = centroid[j] + gamma * (xr[j] - centroid[j]);
            }
            clamp(&mut xe);
            let fe = f(&xe);
            if fe < fr {
                simplex[d] = (xe, fe);
            } else {
                simplex[d] = (xr, fr);
            }
            continue;
        }
        // Contraction
        let mut xc = vec![0.0; d];
        if fr < simplex[d].1 {
            for j in 0..d {
                xc[j] = centroid[j] + rho * (xr[j] - centroid[j]);
            }
        } else {
            for j in 0..d {
                xc[j] = centroid[j] + rho * (simplex[d].0[j] - centroid[j]);
            }
        }
        clamp(&mut xc);
        let fc = f(&xc);
        if fc < fr.min(simplex[d].1) {
            simplex[d] = (xc, fc);
            continue;
        }
        // Shrink
        let best = simplex[0].0.clone();
        for k in 1..=d {
            for j in 0..d {
                simplex[k].0[j] = best[j] + sigma * (simplex[k].0[j] - best[j]);
            }
            clamp(&mut simplex[k].0);
            simplex[k].1 = f(&simplex[k].0);
        }
    }

    simplex.sort_by(|a, b| a.1.partial_cmp(&b.1).unwrap_or(std::cmp::Ordering::Equal));
    simplex.into_iter().next().unwrap()
}

const PRIMES: [usize; 25] = [
    2, 3, 5, 7, 11, 13, 17, 19, 23, 29, 31, 37, 41, 43, 47, 53, 59, 61, 67, 71, 73, 79, 83, 89, 97,
];

fn van_der_corput(mut n: usize, base: usize) -> f64 {
    let mut vdc = 0.0;
    let mut denom = 1.0;
    let bf = base as f64;
    while n > 0 {
        denom *= bf;
        vdc += (n % base) as f64 / denom;
        n /= base;
    }
    vdc
}

/// Low-discrepancy Halton quasi-random sequence in [0, 1]^dim (deterministic for FDS & multi-start optimization).
pub fn halton_points(count: usize, dim: usize) -> Vec<Vec<f64>> {
    let mut pts = Vec::with_capacity(count);
    for i in 1..=count {
        let mut p = Vec::with_capacity(dim);
        for d in 0..dim {
            let base = PRIMES[d % PRIMES.len()];
            p.push(van_der_corput(i + 17, base)); // skip initial transient
        }
        pts.push(p);
    }
    pts
}

/// Deterministic XorShift64 PRNG for reproducible DOE run-order randomization.
#[derive(Debug, Clone)]
pub struct Rng {
    state: u64,
}

impl Rng {
    pub fn new(seed: u64) -> Self {
        Self {
            state: if seed == 0 { 0x9E37_79B9_7F4A_7C15 } else { seed },
        }
    }

    pub fn next_u64(&mut self) -> u64 {
        let mut x = self.state;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.state = x;
        x
    }

    pub fn shuffle<T>(&mut self, slice: &mut [T]) {
        for i in (1..slice.len()).rev() {
            let j = (self.next_u64() as usize) % (i + 1);
            slice.swap(i, j);
        }
    }
}

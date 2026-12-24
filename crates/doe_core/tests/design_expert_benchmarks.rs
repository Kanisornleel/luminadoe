//! Exhaustive scientific & numerical benchmark verification suite for `doe_core`,
//! cross-checked against Stat-Ease Design-Expert conventions, Montgomery's
//! *Design and Analysis of Experiments*, published statistical tables, and
//! independent Python `math` reference calculations.

use doe_core::anova::{
    analyze_anova, compute_factorial_effects, compute_fit_summary, compute_post_hoc,
    generate_factorial_terms, reduce_model, FitSummaryStatus, PostHocMethod,
};
use doe_core::coding::{build_design_matrix, generate_terms_for_order, is_hierarchical};
use doe_core::designs::{
    fractional_defining_relation, generate_ccd, generate_fractional_factorial,
    generate_two_level_factorial, samples, CcdAlpha, CcdConfig, FractionalFactorialConfig,
    TwoLevelFactorialConfig,
};
use doe_core::diagnostics::compute_diagnostics;
use doe_core::evaluation::{evaluate_design, EvaluationRequest};
use doe_core::io::csv::{
    design_table_from_delimited, design_table_to_csv, detect_delimiter, parse_clipboard_matrix,
    parse_delimited,
};
use doe_core::io::dxpx::import_dxpx;
use doe_core::io::json::{load_doex_string, save_doex_string};
use doe_core::math::stats::{
    chi2_inv, chi2_sf, erfc, f_inv, f_sf, noncentral_f_sf, norm_cdf, norm_inv,
    studentized_range_inv, studentized_range_sf, t_cdf, t_inv, t_two_tailed_p,
};
use doe_core::optimization::{
    compute_overlay_grid, run_numerical_optimization, FactorGoal, NumericalOptRequest,
    OverlayCriterion, OverlayRequest, ResponseGoal,
};
use doe_core::prediction::FittedResponseModel;
use doe_core::transform::compute_box_cox;
use doe_core::{
    AnalysisConfig, DesignKind, FactorDef, FactorValue, ModelOrder, ModelTerm, PointType,
    ResponseDef, SelectionCriterion, SelectionMethod, SumOfSquaresType, TransformSpec,
};

fn assert_close(actual: f64, expected: f64, tol: f64, label: &str) {
    assert!(
        actual.is_finite() && (actual - expected).abs() <= tol,
        "{}: expected {:.12e}, got {:.12e} (|diff| = {:.3e} > tol {:.3e})",
        label,
        expected,
        actual,
        (actual - expected).abs(),
        tol
    );
}

// ============================================================================
// 1. Special Functions & Exact Distributions (`math::stats`)
// ============================================================================

#[test]
fn bench_1_erfc_and_normal_precision() {
    // Exact reference values from Python 3.12 `math.erfc` (IEEE-754 f64).
    let erfc_ref: [(f64, f64); 15] = [
        (-6.0, 2.00000000000000000e+00),
        (-4.0, 1.99999998458274209e+00),
        (-2.0, 1.99532226501895282e+00),
        (-0.5, 1.52049987781304652e+00),
        (-0.46875, 1.49261347321793791e+00),
        (-0.1, 1.11246291601828484e+00),
        (0.0, 1.00000000000000000e+00),
        (0.1, 8.87537083981715158e-01),
        (0.46875, 5.07386526782061975e-01),
        (0.5, 4.79500122186953481e-01),
        (1.5, 3.38948535246892738e-02),
        (3.99, 1.67392113645208138e-08),
        (4.0, 1.54172579002800200e-08),
        (4.01, 1.41969394213710518e-08),
        (6.0, 2.15197367124989159e-17),
    ];

    let mut max_abs_err = 0.0_f64;
    let mut max_rel_err = 0.0_f64;
    for &(x, expected) in &erfc_ref {
        let got = erfc(x);
        let abs_err = (got - expected).abs();
        let rel_err = if expected > 0.0 {
            abs_err / expected
        } else {
            abs_err
        };
        max_abs_err = max_abs_err.max(abs_err);
        max_rel_err = max_rel_err.max(rel_err);
        assert!(
            abs_err < 1e-13,
            "erfc({}) abs err {:.3e} >= 1e-13 (got {:.17e}, expected {:.17e})",
            x,
            abs_err,
            got,
            expected
        );
        assert!(
            rel_err < 1e-12,
            "erfc({}) rel err {:.3e} >= 1e-12 (got {:.17e}, expected {:.17e})",
            x,
            rel_err,
            got,
            expected
        );
    }
    println!(
        "[Bench 1a] erfc (15 pts incl. +/-0.46875 & 3.99/4.0/4.01): max_abs_err={:.3e}, max_rel_err={:.3e}",
        max_abs_err, max_rel_err
    );

    // norm_cdf monotonicity & symmetry across [-6, 6]
    let mut prev_cdf = -1.0_f64;
    for i in -120..=120 {
        let z = (i as f64) * 0.05;
        let c = norm_cdf(z);
        assert!(c > prev_cdf, "norm_cdf not strictly increasing at z={}", z);
        let sym_err = (norm_cdf(-z) + c - 1.0).abs();
        assert!(sym_err < 1e-14, "norm_cdf symmetry err {:.3e} at z={}", sym_err, z);
        prev_cdf = c;
    }

    // norm_inv monotonicity & round-trip across p in [1e-6, 1 - 1e-6]
    let probs = [
        1e-6,
        5e-6,
        1e-5,
        1e-4,
        1e-3,
        0.01,
        0.02424,
        0.02425,
        0.02426,
        0.05,
        0.1,
        0.25,
        0.5,
        0.75,
        0.9,
        0.95,
        0.97574,
        0.97575,
        0.97576,
        0.99,
        0.999,
        1.0 - 1e-4,
        1.0 - 1e-5,
        1.0 - 5e-6,
        1.0 - 1e-6,
    ];
    let mut prev_z = f64::NEG_INFINITY;
    let mut max_rt_p = 0.0_f64;
    let mut max_rt_z = 0.0_f64;
    for &p in &probs {
        let z = norm_inv(p);
        assert!(z > prev_z, "norm_inv not strictly increasing at p={}", p);
        let p_back = norm_cdf(z);
        let z_back = norm_inv(p_back);
        let err_p = (p_back - p).abs();
        let err_z = (z_back - z).abs();
        max_rt_p = max_rt_p.max(err_p);
        max_rt_z = max_rt_z.max(err_z);
        assert!(err_p < 1e-12, "norm_cdf(norm_inv({})) err={:.3e}", p, err_p);
        assert!(err_z < 1e-11, "norm_inv(norm_cdf({})) err={:.3e}", z, err_z);
        prev_z = z;
    }
    println!(
        "[Bench 1b] norm_cdf/norm_inv round-trip [1e-6, 1-1e-6]: max_p_err={:.3e}, max_z_err={:.3e}",
        max_rt_p, max_rt_z
    );
}

#[test]
fn bench_1_exact_t_f_chi2_tukey_q_and_noncentral_f() {
    // Standard statistical table values
    let t_val = t_inv(0.975, 10.0);
    assert_close(t_val, 2.2281388519649385, 1e-8, "t_inv(0.975, 10)");
    assert_close(t_cdf(t_val, 10.0), 0.975, 1e-11, "t_cdf round-trip");
    assert_close(t_two_tailed_p(t_val, 10.0), 0.05, 1e-11, "t_two_tailed_p");

    let f_val = f_inv(0.95, 3.0, 16.0);
    assert_close(f_val, 3.238871517453585, 1e-7, "f_inv(0.95, 3, 16)");
    assert_close(f_sf(f_val, 3.0, 16.0), 0.05, 1e-10, "f_sf(F_crit, 3, 16)");
    assert_close(
        f_sf(79.8456482008, 5.0, 7.0),
        5.108109110918e-6,
        1e-10,
        "f_sf(79.8456, 5, 7)",
    );
    assert_close(
        f_sf(66.79707321945859, 3.0, 16.0),
        2.882871275034e-9,
        1e-13,
        "f_sf(66.7971, 3, 16)",
    );

    let c_val = chi2_inv(0.95, 1.0);
    assert_close(c_val, 3.841458820694124, 1e-7, "chi2_inv(0.95, 1)");
    assert_close(chi2_sf(c_val, 1.0), 0.05, 1e-10, "chi2_sf(3.8415, 1)");

    println!(
        "[Bench 1c] t_inv(0.975,10)={:.8}, f_inv(0.95,3,16)={:.7}, chi2_inv(0.95,1)={:.7}",
        t_val, f_val, c_val
    );

    // Exact Tukey Studentized Range Q against published tables (Harter / Montgomery App. Table VII)
    let q_2_10 = studentized_range_inv(0.95, 2, 10.0);
    let q_2_10_exact = std::f64::consts::SQRT_2 * t_inv(0.975, 10.0);
    assert_close(q_2_10, q_2_10_exact, 1e-4, "q_0.05(k=2, df=10) == sqrt(2)*t");

    // Adversarial small-df check for k=2: q_{0.05}(2, df) == sqrt(2) * t_{0.975, df}
    for &df in &[2.0, 3.0, 5.0, 30.0] {
        let q_got = studentized_range_inv(0.95, 2, df);
        let q_ref = std::f64::consts::SQRT_2 * t_inv(0.975, df);
        assert_close(
            q_got,
            q_ref,
            2e-3,
            &format!("q_0.05(k=2, df={:.0}) == sqrt(2)*t", df),
        );
        println!(
            "[Bench 1d-smalldf] q_0.05(k=2, df={:.0}) = {:.6} vs sqrt(2)*t = {:.6} (diff={:.2e})",
            df,
            q_got,
            q_ref,
            (q_got - q_ref).abs()
        );
    }

    let q_cases: [(f64, usize, f64, f64, f64); 5] = [
        (0.95, 3, 12.0, 3.773, 2e-3),
        (0.95, 4, 16.0, 4.046, 2e-3),
        (0.95, 4, 20.0, 3.958, 2e-3),
        (0.95, 5, 10.0, 4.654, 2e-3),
        (0.99, 4, 15.0, 5.252, 3e-3),
    ];
    for &(p, k, df, table_val, tol) in &q_cases {
        let q = studentized_range_inv(p, k, df);
        assert_close(q, table_val, tol, &format!("q_{:.2}(k={}, df={})", 1.0 - p, k, df));
        let sf = studentized_range_sf(q, k, df);
        assert_close(sf, 1.0 - p, 1e-5, &format!("studentized_range_sf roundtrip k={} df={}", k, df));
        // Strictly decreasing survival function
        assert!(studentized_range_sf(q + 0.5, k, df) < sf);
        assert!(studentized_range_sf((q - 0.5).max(0.1), k, df) > sf);
        println!(
            "[Bench 1d] q_{:.2}(k={}, df={:.0}) = {:.6} (table {:.3}, sf={:.6})",
            1.0 - p,
            k,
            df,
            q,
            table_val,
            sf
        );
    }
    println!(
        "[Bench 1d] q_0.05(k=2, df=10) = {:.6} vs sqrt(2)*t = {:.6} (diff={:.2e})",
        q_2_10,
        q_2_10_exact,
        (q_2_10 - q_2_10_exact).abs()
    );

    // Noncentral F power: ncp=0 == alpha, monotonicity across wide range incl. ncp > 1000,
    // and exact Design-Expert 2^3 factorial power check.
    let f_crit_1_4 = f_inv(0.95, 1.0, 4.0);
    assert_close(
        noncentral_f_sf(f_crit_1_4, 1.0, 4.0, 0.0),
        0.05,
        1e-12,
        "noncentral_f_sf(ncp=0) == alpha",
    );
    let ncps = [0.0, 0.5, 1.0, 2.0, 4.0, 8.0, 16.0, 32.0, 100.0, 1500.0];
    let mut prev_pwr = 0.0;
    for &ncp in &ncps {
        let pwr = noncentral_f_sf(f_crit_1_4, 1.0, 4.0, ncp);
        assert!(pwr.is_finite() && (0.0..=1.0).contains(&pwr));
        assert!(
            pwr >= prev_pwr,
            "noncentral_f_sf not monotone at ncp={}: {} < {}",
            ncp,
            pwr,
            prev_pwr
        );
        if ncp > 0.0 && ncp <= 32.0 {
            assert!(pwr > prev_pwr, "noncentral_f_sf should strictly increase at ncp={}", ncp);
        }
        prev_pwr = pwr;
    }

    // Design-Expert 2^3 linear model power check: N=8, df_res=4, Delta/sigma=2.0 => ncp = 8.0, power = 0.57160946
    let pwr_2_3_direct = noncentral_f_sf(f_crit_1_4, 1.0, 4.0, 8.0);
    assert_close(pwr_2_3_direct, 0.57160946, 1e-6, "2^3 linear power (direct)");

    let factors_3: Vec<FactorDef> = (0..3)
        .map(|i| {
            let id = ["A", "B", "C"][i];
            FactorDef::numeric(id, id, "", -1.0, 1.0)
        })
        .collect();
    let cfg_2_3 = TwoLevelFactorialConfig::new(factors_3, vec![ResponseDef::new("R1", "Y", "")]);
    let tbl_2_3 = generate_two_level_factorial(&cfg_2_3).unwrap();
    let lin_terms = generate_terms_for_order(&tbl_2_3.factors, ModelOrder::Linear);
    let eval_2_3 = evaluate_design(&tbl_2_3, &EvaluationRequest::new(lin_terms)).unwrap();
    for term_eval in &eval_2_3.term_evaluations {
        assert_close(term_eval.ncp, 8.0, 1e-10, "2^3 linear ncp");
        assert_close(term_eval.power, 0.57160946, 1e-6, "2^3 linear evaluate_design power");
    }
    println!(
        "[Bench 1e] 2^3 Linear Design-Expert Power (Delta/sigma=2, alpha=0.05, df_res=4, ncp=8): {:.6} (57.16%)",
        pwr_2_3_direct
    );
}

// ============================================================================
// 2. Montgomery Ch. 11 Example 11.1 (2-Factor Rotatable CCD)
// ============================================================================

fn evaluate_actual_equation_2factor(
    eq: &doe_core::anova::ActualEquation,
    time: f64,
    temp: f64,
) -> f64 {
    let mut val = eq.intercept;
    for (lbl, coeff) in &eq.terms {
        let basis = match lbl.as_str() {
            "Time" => time,
            "Temperature" => temp,
            "Time * Temperature" => time * temp,
            "Time²" => time * time,
            "Temperature²" => temp * temp,
            other => panic!("Unexpected actual term label: {}", other),
        };
        val += coeff * basis;
    }
    val
}

#[test]
fn bench_2_montgomery_ccd_anova_equations_fit_summary_and_diagnostics() {
    let table = samples::montgomery_ccd_chemical();
    assert_eq!(table.rows.len(), 13);
    assert_eq!(table.factors.len(), 2);
    assert_eq!(table.responses.len(), 3);

    let quad_terms = generate_terms_for_order(&table.factors, ModelOrder::Quadratic);
    assert_eq!(quad_terms.len(), 5); // A, B, AB, A^2, B^2

    // ---- Response 0: Yield ----
    let cfg_yield = AnalysisConfig::new(0, quad_terms.clone());
    let rep_yield = analyze_anova(&table, &cfg_yield).unwrap();

    // Coded coefficients: [Intercept, A, B, AB, A^2, B^2]
    let exp_yield_beta = [
        79.94,
        0.9949747468305833,
        0.5151650429449553,
        0.25,
        -1.37625,
        -1.00125,
    ];
    assert_eq!(rep_yield.coefficients.len(), 6);
    for (i, &b_exp) in exp_yield_beta.iter().enumerate() {
        assert_close(
            rep_yield.coefficients[i].estimate,
            b_exp,
            1e-9,
            &format!("Yield beta[{}]", i),
        );
    }

    // ANOVA table exact cross-checks
    assert_eq!(rep_yield.model_row.df, 5);
    assert_close(rep_yield.model_row.ss, 28.2477850695, 1e-8, "Yield Model SS");
    assert_close(rep_yield.model_row.ms, 5.6495570139, 1e-8, "Yield Model MS");
    assert_close(
        rep_yield.model_row.f_value.unwrap(),
        79.8456482008,
        1e-7,
        "Yield Model F",
    );
    assert_close(
        rep_yield.model_row.p_value.unwrap(),
        5.1081091109e-6,
        1e-10,
        "Yield Model p",
    );

    let exp_yield_term_ss = [7.91979797, 2.12316017, 0.25, 13.17609783, 6.97392391];
    for (i, &ss_exp) in exp_yield_term_ss.iter().enumerate() {
        assert_close(
            rep_yield.term_rows[i].ss,
            ss_exp,
            1e-6,
            &format!("Yield term[{}] Type III SS", i),
        );
    }

    // Verify Type I (sequential) SS sums strictly to Model SS (even though A^2 and B^2 have corr = -3/23)
    let mut cfg_yield_t1 = cfg_yield.clone();
    cfg_yield_t1.ss_type = SumOfSquaresType::TypeI;
    let rep_yield_t1 = analyze_anova(&table, &cfg_yield_t1).unwrap();
    let sum_t1_ss: f64 = rep_yield_t1.term_rows.iter().map(|r| r.ss).sum();
    assert_close(
        sum_t1_ss,
        rep_yield_t1.model_row.ss,
        1e-10,
        "Yield sum(Type I SS) == Model SS",
    );

    assert_eq!(rep_yield.residual_row.df, 7);
    assert_close(rep_yield.residual_row.ss, 0.4952918536, 1e-8, "Yield Res SS");
    assert_close(rep_yield.residual_row.ms, 0.0707559791, 1e-8, "Yield Res MS");

    let lof = rep_yield.lack_of_fit_row.as_ref().expect("LOF row");
    let pe = rep_yield.pure_error_row.as_ref().expect("Pure Error row");
    assert_eq!(lof.df, 3);
    assert_eq!(pe.df, 4);
    assert_close(lof.ss, 0.2832918536, 1e-8, "Yield LOF SS");
    assert_close(pe.ss, 0.212, 1e-10, "Yield PE SS");
    assert_close(lof.f_value.unwrap(), 1.7817097709, 1e-7, "Yield LOF F");
    assert_close(lof.p_value.unwrap(), 0.2896954626, 1e-7, "Yield LOF p");
    assert!(!lof.significant);

    // Fit Statistics
    assert_close(rep_yield.fit_stats.r_squared, 0.9827683078, 1e-8, "Yield R^2");
    assert_close(rep_yield.fit_stats.adj_r_squared, 0.9704599563, 1e-8, "Yield Adj R^2");
    assert_close(rep_yield.fit_stats.pred_r_squared, 0.9183883530, 1e-8, "Yield Pred R^2");
    assert_close(rep_yield.fit_stats.press, 2.3457698476, 1e-8, "Yield PRESS");
    assert_close(
        rep_yield.fit_stats.adeq_precision,
        23.0179560274,
        1e-7,
        "Yield Adeq Precision",
    );

    println!(
        "[Bench 2a] Yield Quadratic: Model SS={:.6}, F={:.4}, p={:.3e}, LOF F={:.4} (p={:.4}), R2={:.6}, AdjR2={:.6}, PredR2={:.6}, PRESS={:.4}, Adeq={:.4}",
        rep_yield.model_row.ss,
        rep_yield.model_row.f_value.unwrap(),
        rep_yield.model_row.p_value.unwrap(),
        lof.f_value.unwrap(),
        lof.p_value.unwrap(),
        rep_yield.fit_stats.r_squared,
        rep_yield.fit_stats.adj_r_squared,
        rep_yield.fit_stats.pred_r_squared,
        rep_yield.fit_stats.press,
        rep_yield.fit_stats.adeq_precision
    );

    // ---- Response 1: Viscosity ----
    let cfg_visc = AnalysisConfig::new(1, quad_terms.clone());
    let rep_visc = analyze_anova(&table, &cfg_visc).unwrap();
    assert_close(rep_visc.model_row.ss, 324.9918082001, 1e-7, "Viscosity Model SS");
    assert_close(rep_visc.residual_row.ss, 36.2389610307, 1e-7, "Viscosity Res SS");
    assert_close(
        rep_visc.model_row.f_value.unwrap(),
        12.5552311253,
        1e-7,
        "Viscosity Model F",
    );
    assert_close(rep_visc.pure_error_row.as_ref().unwrap().ss, 10.0, 1e-9, "Viscosity PE SS");
    assert_close(
        rep_visc.lack_of_fit_row.as_ref().unwrap().f_value.unwrap(),
        3.4985281374,
        1e-7,
        "Viscosity LOF F",
    );
    assert_close(rep_visc.fit_stats.r_squared, 0.8996791965, 1e-8, "Viscosity R^2");
    assert_close(rep_visc.fit_stats.adj_r_squared, 0.8280214797, 1e-8, "Viscosity Adj R^2");
    assert_close(rep_visc.fit_stats.pred_r_squared, 0.4402105674, 1e-8, "Viscosity Pred R^2");
    assert_close(rep_visc.fit_stats.press, 202.2131673293, 1e-7, "Viscosity PRESS");

    // ---- Response 2: Molecular Weight ----
    let cfg_mw = AnalysisConfig::new(2, quad_terms.clone());
    let rep_mw = analyze_anova(&table, &cfg_mw).unwrap();
    assert_close(rep_mw.model_row.ss, 654611.3138964105, 1e-5, "MW Model SS");
    assert_close(rep_mw.residual_row.ss, 207896.3784112818, 1e-5, "MW Res SS");
    assert_close(rep_mw.model_row.f_value.unwrap(), 4.4082337867, 1e-7, "MW Model F");
    assert_close(rep_mw.pure_error_row.as_ref().unwrap().ss, 65720.0, 1e-7, "MW PE SS");
    assert_close(rep_mw.fit_stats.r_squared, 0.7589628704, 1e-8, "MW R^2");
    assert_close(rep_mw.fit_stats.adj_r_squared, 0.5867934921, 1e-8, "MW Adj R^2");
    assert_close(rep_mw.fit_stats.pred_r_squared, -0.2912574974, 1e-7, "MW Pred R^2");

    // ---- Verify Actual Equation == Coded Equation on ALL 13 runs (< 1e-9) for all 3 responses ----
    for (r_name, rep) in [
        ("Yield", &rep_yield),
        ("Viscosity", &rep_visc),
        ("MW", &rep_mw),
    ] {
        assert_eq!(rep.actual_equations.len(), 1);
        let eq = &rep.actual_equations[0];
        let b: Vec<f64> = rep.coefficients.iter().map(|c| c.estimate).collect();
        let mut max_eq_diff = 0.0_f64;
        for row in &table.rows {
            let t_act = row.factors[0].as_f64().unwrap();
            let u_act = row.factors[1].as_f64().unwrap();
            let x1 = table.factors[0].encode_numeric(t_act).unwrap();
            let x2 = table.factors[1].encode_numeric(u_act).unwrap();
            let y_coded = b[0] + b[1] * x1 + b[2] * x2 + b[3] * x1 * x2 + b[4] * x1 * x1 + b[5] * x2 * x2;
            let y_actual = evaluate_actual_equation_2factor(eq, t_act, u_act);
            let diff = (y_actual - y_coded).abs();
            max_eq_diff = max_eq_diff.max(diff);
            assert!(
                diff < 1e-9,
                "{} run {}: actual eq ({}) != coded eq ({}), diff={:.3e}",
                r_name,
                row.std_order,
                y_actual,
                y_coded,
                diff
            );
        }
        println!("[Bench 2b] {} Actual vs Coded eq max diff across 13 runs: {:.3e}", r_name, max_eq_diff);
    }

    // ---- Fit Summary: Recommends Quadratic for Yield, flags Cubic as Aliased ----
    let fs = compute_fit_summary(&table, 0, TransformSpec::None, true).unwrap();
    assert_eq!(fs.suggested_order, ModelOrder::Quadratic);
    let quad_seq = fs
        .sequential_ss
        .iter()
        .find(|r| r.order == ModelOrder::Quadratic)
        .expect("Quadratic row in FitSummary");
    let cubic_seq = fs
        .sequential_ss
        .iter()
        .find(|r| r.order == ModelOrder::Cubic)
        .expect("Cubic row in FitSummary");
    assert_eq!(quad_seq.status, FitSummaryStatus::Suggested);
    assert_eq!(cubic_seq.status, FitSummaryStatus::Aliased);
    println!(
        "[Bench 2c] Fit Summary Yield: suggested={:?}, Quadratic p={:.3e}, Cubic status={:?}",
        fs.suggested_order,
        quad_seq.p_value.unwrap(),
        cubic_seq.status
    );

    // ---- Diagnostics: sum(residuals)==0, sum(leverages)==rank==6, Cook's D / DFFITS / R-Student consistent ----
    let diag = compute_diagnostics(&table, &cfg_yield).unwrap();
    assert_eq!(diag.n, 13);
    assert_eq!(diag.rank, 6);
    assert_eq!(diag.df_res, 7);

    let sum_res: f64 = diag.rows.iter().map(|r| r.residual).sum();
    let sum_lev: f64 = diag.rows.iter().map(|r| r.leverage).sum();
    assert_close(sum_res, 0.0, 1e-11, "sum(residuals) == 0");
    assert_close(sum_lev, 6.0, 1e-11, "sum(leverages) == rank == 6");

    let df_f = diag.df_res as f64;
    let rank_f = diag.rank as f64;
    for r in &diag.rows {
        assert!(r.internally_studentized.is_finite());
        assert!(r.externally_studentized.is_finite());
        assert!(r.cooks_distance.is_finite() && r.cooks_distance >= 0.0);
        assert!(r.dffits.is_finite());
        assert_eq!(r.dfbetas.len(), 6);
        assert!(r.dfbetas.iter().all(|v| v.is_finite()));

        // Exact algebraic consistency checks
        let h_ratio = r.leverage / (1.0 - r.leverage);
        let expected_cook = (r.internally_studentized.powi(2) / rank_f) * h_ratio;
        let expected_t = r.internally_studentized
            * ((df_f - 1.0) / (df_f - r.internally_studentized.powi(2))).sqrt();
        let expected_dffits = expected_t * h_ratio.sqrt();
        assert_close(r.cooks_distance, expected_cook, 1e-12, "Cook's D identity");
        assert_close(r.externally_studentized, expected_t, 1e-12, "R-student identity");
        assert_close(r.dffits, expected_dffits, 1e-12, "DFFITS identity");
    }
    println!(
        "[Bench 2d] Diagnostics: sum_res={:.3e}, sum_lev={:.12}, max_cook={:.4}, max_|t_i|={:.4}",
        sum_res,
        sum_lev,
        diag.rows.iter().map(|r| r.cooks_distance).fold(0.0_f64, f64::max),
        diag.rows.iter().map(|r| r.externally_studentized.abs()).fold(0.0_f64, f64::max)
    );
}

#[test]
fn bench_2_montgomery_ccd_optimization_overlay_prediction_and_confirmation() {
    let table = samples::montgomery_ccd_chemical();
    let quad_terms = generate_terms_for_order(&table.factors, ModelOrder::Quadratic);
    let m_yield = FittedResponseModel::fit(&table, &AnalysisConfig::new(0, quad_terms.clone())).unwrap();
    let m_visc = FittedResponseModel::fit(&table, &AnalysisConfig::new(1, quad_terms.clone())).unwrap();
    let m_mw = FittedResponseModel::fit(&table, &AnalysisConfig::new(2, quad_terms.clone())).unwrap();
    let models = vec![m_yield.clone(), m_visc, m_mw];

    // Multi-response Numerical Optimization:
    // Maximize Yield (75.6..80.3), Viscosity in [62, 68], Molecular Weight <= 3400 (minimize or in-range [2900, 3400])
    let factor_goals = vec![
        FactorGoal::in_range(0, 80.0, 90.0),
        FactorGoal::in_range(1, 170.0, 180.0),
    ];
    let response_goals = vec![
        ResponseGoal::maximize(0, 75.6, 80.3),
        ResponseGoal::in_range(1, 62.0, 68.0),
        ResponseGoal::in_range(2, 2500.0, 3400.0),
    ];
    let opt_req = NumericalOptRequest::new(factor_goals, response_goals);
    let opt_res = run_numerical_optimization(&models, &opt_req).unwrap();
    assert!(!opt_res.solutions.is_empty());

    let best = &opt_res.solutions[0];
    let best_time = best.factor_values[0].as_f64().unwrap();
    let best_temp = best.factor_values[1].as_f64().unwrap();
    let pred_yield = best.predicted_responses[0];
    let pred_visc = best.predicted_responses[1];
    let pred_mw = best.predicted_responses[2];

    assert!(best.overall_desirability > 0.7, "Expected high desirability, got {}", best.overall_desirability);
    assert!((80.0..=90.0).contains(&best_time));
    assert!((170.0..=180.0).contains(&best_temp));
    assert!(pred_yield > 79.0, "Expected Yield > 79, got {}", pred_yield);
    assert!(
        (62.0 - 1e-6..=68.0 + 1e-6).contains(&pred_visc),
        "Viscosity {} outside [62, 68]",
        pred_visc
    );
    assert!(pred_mw <= 3400.0 + 1e-4, "MW {} > 3400", pred_mw);

    // Graphical Overlay Sweet Spot
    let overlay_req = OverlayRequest {
        factor_x: 0,
        factor_y: 1,
        held_values: m_yield.default_held_values(),
        res_x: 51,
        res_y: 51,
        criteria: vec![
            OverlayCriterion { response_index: 0, lower: Some(78.5), upper: None },
            OverlayCriterion { response_index: 1, lower: Some(62.0), upper: Some(68.0) },
            OverlayCriterion { response_index: 2, lower: None, upper: Some(3400.0) },
        ],
    };
    let overlay = compute_overlay_grid(&models, &overlay_req).unwrap();
    assert!(
        overlay.feasible_fraction > 0.0 && overlay.feasible_fraction < 1.0,
        "Expected interior Sweet Spot feasible_fraction in (0,1), got {}",
        overlay.feasible_fraction
    );
    // Verify optimal point lies strictly inside the overlay feasible region
    assert!(pred_yield >= 78.5 && (62.0 - 1e-6..=68.0 + 1e-6).contains(&pred_visc) && pred_mw <= 3400.0 + 1e-4);
    // Verify at least one grid cell within 1 grid step of (best_time, best_temp) is marked feasible
    let dx = (90.0 - 80.0) / 50.0;
    let dy = (180.0 - 170.0) / 50.0;
    let near_feasible = overlay.y_values.iter().enumerate().any(|(iy, &yv)| {
        overlay.x_values.iter().enumerate().any(|(ix, &xv)| {
            overlay.feasible[iy][ix] && (xv - best_time).abs() <= 1.5 * dx && (yv - best_temp).abs() <= 1.5 * dy
        })
    });
    assert!(near_feasible, "Optimal point ({:.3}, {:.3}) is not inside/adjacent to overlay feasible grid", best_time, best_temp);

    println!(
        "[Bench 2e] Multi-Response Opt: Time={:.3} min, Temp={:.3} °F -> Yield={:.3}%, Visc={:.3} cP, MW={:.1}, D={:.4}; Overlay sweet spot={:.1}%",
        best_time, best_temp, pred_yield, pred_visc, pred_mw, best.overall_desirability, 100.0 * overlay.feasible_fraction
    );

    // Point Prediction: CI ⊂ PI ⊂ TI
    let pred = m_yield.point_prediction(&best.factor_values, 3, 0.05, 0.99).unwrap();
    assert_close(pred.predicted_mean, pred.predicted_median, 1e-12, "untransformed mean == median");
    assert!(
        pred.ti_low < pred.pi_low
            && pred.pi_low < pred.ci_low
            && pred.ci_low < pred.predicted_mean
            && pred.predicted_mean < pred.ci_high
            && pred.ci_high < pred.pi_high
            && pred.pi_high < pred.ti_high,
        "Expected TI_lo < PI_lo < CI_lo < mean < CI_hi < PI_hi < TI_hi, got TI=[{:.3},{:.3}], PI=[{:.3},{:.3}], CI=[{:.3},{:.3}], mean={:.3}",
        pred.ti_low, pred.ti_high, pred.pi_low, pred.pi_high, pred.ci_low, pred.ci_high, pred.predicted_mean
    );

    // Confirmation Run: mean inside 95% PI -> pass; far outside -> fail
    let pass_obs = [pred.predicted_mean - 0.1, pred.predicted_mean, pred.predicted_mean + 0.1];
    let conf_pass = m_yield.evaluate_confirmation(&best.factor_values, &pass_obs, 0.05).unwrap();
    assert!(conf_pass.passed, "Confirmation inside 95% PI should pass");

    let fail_obs = [pred.predicted_mean - 5.0, pred.predicted_mean - 4.8, pred.predicted_mean - 5.2];
    let conf_fail = m_yield.evaluate_confirmation(&best.factor_values, &fail_obs, 0.05).unwrap();
    assert!(!conf_fail.passed, "Confirmation far outside 95% PI should fail");

    println!(
        "[Bench 2f] Point Prediction (n=3): mean={:.4}, 95% CI=[{:.4},{:.4}], 95% PI=[{:.4},{:.4}], 95%/99% TI=[{:.4},{:.4}]; confirm pass={}, fail={}",
        pred.predicted_mean, pred.ci_low, pred.ci_high, pred.pi_low, pred.pi_high, pred.ti_low, pred.ti_high, conf_pass.passed, conf_fail.passed
    );
}

// ============================================================================
// 3. Montgomery Ch. 3 Example 3.1 (One-Way Categoric ANOVA & Post-Hoc)
// ============================================================================

#[test]
fn bench_3_montgomery_one_way_etch_rate_and_post_hoc() {
    let table = samples::one_way_etch_rate();
    let terms = vec![ModelTerm::main(0)];
    let config = AnalysisConfig::new(0, terms);
    let rep = analyze_anova(&table, &config).unwrap();

    // Exact textbook Montgomery Ch. 3 Example 3.1 values
    assert_eq!(rep.model_row.df, 3);
    assert_close(rep.model_row.ss, 66870.55, 1e-8, "Etch SS_Treatment");
    assert_close(rep.model_row.ms, 22290.1833333333, 1e-7, "Etch MS_Treatment");
    assert_eq!(rep.residual_row.df, 16);
    assert_close(rep.residual_row.ss, 5339.20, 1e-8, "Etch SS_Error");
    assert_close(rep.residual_row.ms, 333.70, 1e-8, "Etch MS_Error");
    assert_close(rep.model_row.f_value.unwrap(), 66.7970732195, 1e-7, "Etch F");
    assert_close(rep.model_row.p_value.unwrap(), 2.882871275e-9, 1e-12, "Etch p");
    assert_close(rep.fit_stats.r_squared, 0.9260598454, 1e-8, "Etch R^2");

    // Post-hoc: Tukey HSD, Fisher LSD, Bonferroni
    let tukey = compute_post_hoc(&table, &config, 0, PostHocMethod::TukeyHsd).unwrap();
    let lsd = compute_post_hoc(&table, &config, 0, PostHocMethod::FisherLsd).unwrap();
    let bonf = compute_post_hoc(&table, &config, 0, PostHocMethod::Bonferroni).unwrap();

    let exp_means = [("160", 551.2), ("180", 587.4), ("200", 625.4), ("220", 707.0)];
    for (i, &(lvl, exp_m)) in exp_means.iter().enumerate() {
        assert_eq!(tukey.levels[i].level, lvl);
        assert_close(tukey.levels[i].ls_mean, exp_m, 1e-9, &format!("LS-mean {}", lvl));
        assert_close(tukey.levels[i].observed_mean, exp_m, 1e-9, &format!("Obs-mean {}", lvl));
    }

    let se_diff_exp = (333.70_f64 * 2.0 / 5.0).sqrt(); // 11.55335449
    assert_close(tukey.critical_value, 4.046093, 2e-3, "Tukey q_crit(4, 16)");
    assert_close(lsd.critical_value, t_inv(0.975, 16.0), 1e-8, "LSD t_crit(16)");
    assert_close(bonf.critical_value, t_inv(1.0 - 0.05 / 12.0, 16.0), 1e-8, "Bonf t_crit");

    let hsd_crit_diff = tukey.pairs[0].critical_diff;
    let lsd_crit_diff = lsd.pairs[0].critical_diff;
    let bonf_crit_diff = bonf.pairs[0].critical_diff;
    assert!(
        lsd_crit_diff < hsd_crit_diff && hsd_crit_diff < bonf_crit_diff,
        "Expected LSD ({:.3}) < Tukey HSD ({:.3}) < Bonferroni ({:.3})",
        lsd_crit_diff,
        hsd_crit_diff,
        bonf_crit_diff
    );

    // Verify all 6 pairs significant under all 3 methods & exact Tukey p-values for closest pairs
    for p in &tukey.pairs {
        assert_close(p.std_error, se_diff_exp, 1e-8, "Tukey SE_diff");
        assert!(p.significant, "Pair {} vs {} should be significant under Tukey HSD", p.level_a, p.level_b);
        if p.level_a == "160" && p.level_b == "180" {
            assert_close(p.diff.abs(), 36.2, 1e-9, "160-180 diff");
            assert_close(p.q_stat.unwrap(), 4.431140, 1e-5, "160-180 q");
            assert_close(p.p_value, 0.029428, 2e-4, "160-180 Tukey p");
        }
        if p.level_a == "180" && p.level_b == "200" {
            assert_close(p.diff.abs(), 38.0, 1e-9, "180-200 diff");
            assert_close(p.q_stat.unwrap(), 4.651473, 1e-5, "180-200 q");
            assert_close(p.p_value, 0.021599, 2e-4, "180-200 Tukey p");
        }
    }
    assert!(lsd.pairs.iter().all(|p| p.significant));
    assert!(bonf.pairs.iter().all(|p| p.significant));

    // Compact Letter Display (Piepho 2004 lowercase convention: highest mean -> "a"):
    // 220 (707.0) -> "a", 200 (625.4) -> "b", 180 (587.4) -> "c", 160 (551.2) -> "d"
    let expected_cld = vec![("160", "d"), ("180", "c"), ("200", "b"), ("220", "a")];
    let letters: Vec<(&str, &str)> = tukey
        .levels
        .iter()
        .map(|l| (l.level.as_str(), l.grouping_letters.as_str()))
        .collect();
    assert_eq!(letters, expected_cld);
    let lsd_letters: Vec<(&str, &str)> = lsd
        .levels
        .iter()
        .map(|l| (l.level.as_str(), l.grouping_letters.as_str()))
        .collect();
    let bonf_letters: Vec<(&str, &str)> = bonf
        .levels
        .iter()
        .map(|l| (l.level.as_str(), l.grouping_letters.as_str()))
        .collect();
    assert_eq!(lsd_letters, expected_cld);
    assert_eq!(bonf_letters, expected_cld);
    println!(
        "[Bench 3] Etch Rate One-Way: SS_Tr={:.2}, SS_E={:.2}, F={:.3}, R2={:.5}; CritDiff LSD={:.3} < HSD={:.3} < Bonf={:.3}; CLD={:?}",
        rep.model_row.ss,
        rep.residual_row.ss,
        rep.model_row.f_value.unwrap(),
        rep.fit_stats.r_squared,
        lsd_crit_diff,
        hsd_crit_diff,
        bonf_crit_diff,
        letters
    );
}

// ============================================================================
// 4. Montgomery Ch. 6 Example 6.2 (2^4 Filtration Rate)
// ============================================================================

#[test]
fn bench_4_montgomery_filtration_2k_effects_lenth_and_reduced_anova() {
    let table = samples::montgomery_2k_filtration();
    let all_15 = generate_factorial_terms(&table.factors, 4);
    assert_eq!(all_15.len(), 15);

    let eff_rep = compute_factorial_effects(&table, 0, TransformSpec::None, &all_15, true, 0.05).unwrap();
    assert!(eff_rep.using_lenth);
    assert_eq!(eff_rep.effects.len(), 15);

    // Exact 15 effects from Montgomery Table 6.12
    let expected_effects: [(&str, f64); 15] = [
        ("A", 21.625),
        ("B", 3.125),
        ("C", 9.875),
        ("D", 14.625),
        ("AB", 0.125),
        ("AC", -18.125),
        ("AD", 16.625),
        ("BC", 2.375),
        ("BD", -0.375),
        ("CD", -1.125),
        ("ABC", 1.875),
        ("ABD", 4.125),
        ("ACD", -1.625),
        ("BCD", -2.625),
        ("ABCD", 1.375),
    ];

    let mut pct_sum = 0.0;
    for &(lbl, exp_eff) in &expected_effects {
        let row = eff_rep
            .effects
            .iter()
            .find(|r| r.label == lbl)
            .unwrap_or_else(|| panic!("Missing effect '{}'", lbl));
        assert_close(row.effect, exp_eff, 1e-10, &format!("Effect {}", lbl));
        assert_close(row.ss, 4.0 * exp_eff * exp_eff, 1e-10, &format!("SS {}", lbl));
        pct_sum += row.percent_contribution;

        let is_active = matches!(lbl, "A" | "C" | "D" | "AC" | "AD");
        assert_eq!(
            row.exceeds_t_limit, is_active,
            "Effect {} exceeds_t_limit expected {}, got {}",
            lbl, is_active, row.exceeds_t_limit
        );
    }
    assert_close(pct_sum, 100.0, 1e-9, "% Contribution sums to 100");

    // Exact Lenth's PSE, ME, SME
    assert_close(eff_rep.pse, 2.625, 1e-10, "Lenth PSE");
    let exp_me = t_inv(0.975, 5.0) * 2.625;
    let gamma = 0.5 * (1.0 + 0.95_f64.powf(1.0 / 15.0));
    let exp_sme = t_inv(gamma, 5.0) * 2.625;
    assert_close(eff_rep.me, exp_me, 1e-9, "Lenth ME");
    assert_close(eff_rep.sme, exp_sme, 1e-9, "Lenth SME");

    // Reduced model {A, C, D, AC, AD} ANOVA
    let reduced_terms = vec![
        ModelTerm::main(0),
        ModelTerm::main(2),
        ModelTerm::main(3),
        ModelTerm::interaction2(0, 2),
        ModelTerm::interaction2(0, 3),
    ];
    let red_rep = analyze_anova(&table, &AnalysisConfig::new(0, reduced_terms)).unwrap();
    assert_eq!(red_rep.model_row.df, 5);
    assert_eq!(red_rep.residual_row.df, 10);
    assert_close(red_rep.model_row.ss, 5535.8125, 1e-9, "Reduced Model SS");
    assert_close(red_rep.residual_row.ss, 195.125, 1e-9, "Reduced Res SS");
    assert_close(red_rep.residual_row.ms, 19.5125, 1e-9, "Reduced MS_Res");
    assert_close(red_rep.model_row.f_value.unwrap(), 56.7411915439, 1e-7, "Reduced Model F");
    assert_close(red_rep.fit_stats.r_squared, 0.9659523446, 1e-8, "Reduced R^2");

    println!(
        "[Bench 4] 2^4 Filtration: PSE={:.4}, ME={:.4}, SME={:.4}; Reduced {{A,C,D,AC,AD}} SS_Mod={:.4}, SS_Res={:.4}, F={:.4}, R2={:.5}",
        eff_rep.pse,
        eff_rep.me,
        eff_rep.sme,
        red_rep.model_row.ss,
        red_rep.residual_row.ss,
        red_rep.model_row.f_value.unwrap(),
        red_rep.fit_stats.r_squared
    );
}

// ============================================================================
// 5. Blocked Factorial + Curvature Test
// ============================================================================

#[test]
fn bench_5_blocked_factorial_curvature_ss_conservation_and_r2_block_invariance() {
    // Part A: Montgomery 2^2 + 5 center points
    let t_curv = samples::montgomery_2k_center_yield();
    let terms_2fi = generate_terms_for_order(&t_curv.factors, ModelOrder::TwoFI);
    let mut cfg_curv = AnalysisConfig::new(0, terms_2fi);
    cfg_curv.include_curvature = true;

    let rep_curv = analyze_anova(&t_curv, &cfg_curv).unwrap();
    let curv_row = rep_curv.curvature_row.as_ref().expect("Curvature row");
    assert_close(rep_curv.model_row.ss, 5.25, 1e-10, "2^2+center SS_Model");
    assert_close(curv_row.ss, 10.658, 1e-10, "2^2+center SS_Curvature");
    assert_close(rep_curv.residual_row.ss, 0.212, 1e-10, "2^2+center SS_Res");
    assert_close(
        rep_curv.model_row.ss + curv_row.ss + rep_curv.residual_row.ss,
        rep_curv.total_row.ss,
        1e-11,
        "2^2+center SS conservation",
    );
    assert_close(curv_row.f_value.unwrap(), 201.0943396226, 1e-7, "2^2+center F_Curv");
    assert!(curv_row.significant);
    assert!(rep_curv.alerts.iter().any(|a| a.code == "CURVATURE_SIGNIFICANT"));

    // Part B: Custom blocked 2^3 factorial (2 blocks confounding ABC) + 3 center points per block = 14 runs
    let factors = vec![
        FactorDef::numeric("A", "Temp", "C", 100.0, 200.0),
        FactorDef::numeric("B", "Pressure", "bar", 1.0, 5.0),
        FactorDef::numeric("C", "Flow", "L/min", 10.0, 30.0),
    ];
    let mut fcfg = TwoLevelFactorialConfig::new(factors, vec![ResponseDef::new("R1", "Yield", "%")]);
    fcfg.num_blocks = 2;
    fcfg.center_points_per_block = 3;
    fcfg.randomize = false;

    let mut blocked_a = generate_two_level_factorial(&fcfg).unwrap();
    let mut blocked_b = blocked_a.clone();
    assert_eq!(blocked_a.rows.len(), 14);

    let noise = [
        0.12, -0.09, 0.07, -0.10, 0.15, -0.08, -0.07, // Block 1 (4 fact + 3 ctr)
        -0.11, 0.08, -0.06, 0.09, -0.14, 0.11, 0.03, // Block 2 (4 fact + 3 ctr)
    ];

    for (i, (ra, rb)) in blocked_a.rows.iter_mut().zip(blocked_b.rows.iter_mut()).enumerate() {
        let xa = blocked_a.factors[0].encode_numeric(ra.factors[0].as_f64().unwrap()).unwrap();
        let xb = blocked_a.factors[1].encode_numeric(ra.factors[1].as_f64().unwrap()).unwrap();
        let xc = blocked_a.factors[2].encode_numeric(ra.factors[2].as_f64().unwrap()).unwrap();
        let base_y = 50.0 + 4.5 * xa - 3.0 * xb + 2.0 * xc + 1.8 * xa * xb
            - 5.0 * (xa * xa + xb * xb + xc * xc)
            + noise[i];
        let blk_shift_a = if ra.block == 2 { 12.0 } else { 0.0 };
        let blk_shift_b = if rb.block == 2 { 1000.0 } else { 0.0 };
        ra.responses[0] = Some(base_y + blk_shift_a);
        rb.responses[0] = Some(base_y + blk_shift_b);
    }

    let terms_3_2fi = generate_terms_for_order(&blocked_a.factors, ModelOrder::TwoFI);
    let mut acfg = AnalysisConfig::new(0, terms_3_2fi);
    acfg.include_blocks = true;
    acfg.include_curvature = true;

    let rep_a = analyze_anova(&blocked_a, &acfg).unwrap();
    let rep_b = analyze_anova(&blocked_b, &acfg).unwrap();

    let blk_a = rep_a.block_row.as_ref().expect("Block row");
    let curv_a = rep_a.curvature_row.as_ref().expect("Curvature row");

    // Exact SS conservation: SS_Block + SS_Model + SS_Curvature + SS_Residual == SS_Total
    let ss_sum = blk_a.ss + rep_a.model_row.ss + curv_a.ss + rep_a.residual_row.ss;
    assert_close(ss_sum, rep_a.total_row.ss, 1e-9, "Blocked 2^3+center SS conservation");
    assert_eq!(
        blk_a.df + rep_a.model_row.df + curv_a.df + rep_a.residual_row.df,
        rep_a.total_row.df
    );

    assert!(curv_a.significant);
    assert!(rep_a.alerts.iter().any(|a| a.code == "CURVATURE_SIGNIFICANT"));

    // Verify R^2 strictly excludes SS_Block (and SS_Curvature) & is invariant to massive block shift (+12 vs +1000)!
    let r2_excl_blk = rep_a.model_row.ss / (rep_a.model_row.ss + rep_a.residual_row.ss);
    assert_close(rep_a.fit_stats.r_squared, r2_excl_blk, 1e-12, "R^2 excludes Block & Curvature SS");
    assert_close(rep_a.model_row.ss, rep_b.model_row.ss, 1e-8, "SS_Model invariant to block shift");
    assert_close(curv_a.ss, rep_b.curvature_row.as_ref().unwrap().ss, 1e-8, "SS_Curv invariant to block shift");
    assert_close(rep_a.residual_row.ss, rep_b.residual_row.ss, 1e-8, "SS_Res invariant to block shift");
    assert_close(rep_a.fit_stats.r_squared, rep_b.fit_stats.r_squared, 1e-10, "R^2 invariant to block shift");

    println!(
        "[Bench 5] Blocked 2^3+Ctr: SS_Blk={:.3}, SS_Mod={:.3}, SS_Curv={:.3} (F={:.1}), SS_Res={:.4}, SS_Tot={:.3} (err={:.2e}); R2={:.6} (block-shift invariant!)",
        blk_a.ss,
        rep_a.model_row.ss,
        curv_a.ss,
        curv_a.f_value.unwrap(),
        rep_a.residual_row.ss,
        rep_a.total_row.ss,
        (ss_sum - rep_a.total_row.ss).abs(),
        rep_a.fit_stats.r_squared
    );
}

// ============================================================================
// 6. Box-Cox Transformation & Back-Transform Prediction
// ============================================================================

#[test]
fn bench_6_box_cox_lognormal_and_back_transform_mean_vs_median() {
    // 2-factor rotatable CCD with 5 center points (13 runs) and strong lognormal response:
    // y = exp(2.0 + 0.6*A - 0.4*B + 0.02*noise)
    let factors = vec![
        FactorDef::numeric("A", "A", "", -1.0, 1.0),
        FactorDef::numeric("B", "B", "", -1.0, 1.0),
    ];
    let mut cfg = CcdConfig::new(factors, vec![ResponseDef::new("R1", "Rate", "1/s")], CcdAlpha::Rotatable, 5);
    cfg.randomize = false;
    let mut table = generate_ccd(&cfg).unwrap();

    // Small zero-mean noise in log space so true model is linear in ln(y) with non-zero sigma
    let log_noise = [
        0.5, -0.4, -0.3, 0.6, -0.5, 0.4, 0.2, -0.6, 0.7, -0.5, 0.1, -0.4, 0.2,
    ];
    let mut raw_y = Vec::with_capacity(table.rows.len());
    for (i, row) in table.rows.iter_mut().enumerate() {
        let a = row.factors[0].as_f64().unwrap();
        let b = row.factors[1].as_f64().unwrap();
        let y = (2.0 + 0.6 * a - 0.4 * b + 0.02 * log_noise[i]).exp();
        row.responses[0] = Some(y);
        raw_y.push(y);
    }

    let lin_terms = generate_terms_for_order(&table.factors, ModelOrder::Linear);
    let enc = build_design_matrix(&table, &lin_terms, Some(0), true, false).unwrap();
    let bc = compute_box_cox(&enc.x, &raw_y, TransformSpec::None, 0.0).unwrap();

    assert!(
        bc.best_lambda.abs() < 0.15,
        "Expected Box-Cox best_lambda near 0.0, got {:.4} (CI [{:.4}, {:.4}])",
        bc.best_lambda,
        bc.ci_low,
        bc.ci_high
    );
    assert!(
        bc.ci_low < 0.0 && bc.ci_high > 0.0,
        "Expected 0.0 inside Box-Cox 95% CI [{:.4}, {:.4}]",
        bc.ci_low,
        bc.ci_high
    );
    assert!(
        bc.ci_high < 1.0,
        "Expected 1.0 outside Box-Cox 95% CI [{:.4}, {:.4}]",
        bc.ci_low,
        bc.ci_high
    );
    assert_eq!(bc.recommended_transform, TransformSpec::NaturalLog { k: 0.0 });

    // Fit NaturalLog model and verify back-transformed predicted_mean > predicted_median
    let mut log_cfg = AnalysisConfig::new(0, lin_terms);
    log_cfg.transform = TransformSpec::NaturalLog { k: 0.0 };
    let fitted = FittedResponseModel::fit(&table, &log_cfg).unwrap();
    let pt = vec![FactorValue::Numeric(0.5), FactorValue::Numeric(-0.5)];
    let pred = fitted.point_prediction(&pt, 1, 0.05, 0.99).unwrap();

    assert!(
        pred.predicted_mean > pred.predicted_median,
        "Under NaturalLog, expected predicted_mean ({:.6}) > predicted_median ({:.6})",
        pred.predicted_mean,
        pred.predicted_median
    );
    assert_close(
        pred.predicted_median,
        pred.predicted_transformed.exp(),
        1e-12,
        "NaturalLog predicted_median == exp(y_hat)",
    );
    let expected_mean = (pred.predicted_transformed + 0.5 * pred.std_dev * pred.std_dev).exp();
    assert_close(
        pred.predicted_mean,
        expected_mean,
        1e-12,
        "NaturalLog predicted_mean == exp(y_hat + 0.5*s^2)",
    );

    println!(
        "[Bench 6] Box-Cox Lognormal: best_lambda={:.4}, 95% CI=[{:.4},{:.4}], rec={:?}; NaturalLog pred_median={:.6} < pred_mean={:.6}",
        bc.best_lambda, bc.ci_low, bc.ci_high, bc.recommended_transform, pred.predicted_median, pred.predicted_mean
    );
}

// ============================================================================
// 7. Auto Model Reduction with Strict Hierarchy (All 9 Method x Criterion Pairs)
// ============================================================================

#[test]
fn bench_7_auto_model_reduction_strict_hierarchy_all_methods_and_criteria() {
    let methods = [
        SelectionMethod::Backward,
        SelectionMethod::Forward,
        SelectionMethod::Stepwise,
    ];
    let criteria = [
        SelectionCriterion::PValue,
        SelectionCriterion::AICc,
        SelectionCriterion::BIC,
    ];

    // ---- Case A: Pure 2FI hierarchy (A=0, B=+5, AB=+6, C=0 + small noise) on 3-factor CCD (20 runs) ----
    let f3 = vec![
        FactorDef::numeric("A", "A", "", -1.0, 1.0),
        FactorDef::numeric("B", "B", "", -1.0, 1.0),
        FactorDef::numeric("C", "C", "", -1.0, 1.0),
    ];
    let mut cfg3 = CcdConfig::new(f3, vec![ResponseDef::new("R1", "Y", "")], CcdAlpha::Rotatable, 6);
    cfg3.randomize = false;
    let mut tbl_a = generate_ccd(&cfg3).unwrap();
    let noise20 = [
        0.18, -0.21, 0.14, -0.11, -0.19, 0.22, -0.13, 0.10, 0.15, -0.16, -0.12, 0.17, 0.08, -0.09,
        0.20, -0.18, 0.06, -0.14, 0.11, -0.07,
    ];
    for (i, row) in tbl_a.rows.iter_mut().enumerate() {
        let a = row.factors[0].as_f64().unwrap();
        let b = row.factors[1].as_f64().unwrap();
        // Zero linear A, strong B and AB, zero C/AC/BC/quadratics
        row.responses[0] = Some(50.0 + 5.0 * b + 6.0 * a * b + noise20[i]);
    }
    let cand_a = generate_terms_for_order(&tbl_a.factors, ModelOrder::Quadratic);
    let base_a = AnalysisConfig::new(0, cand_a.clone());

    let t_a = ModelTerm::main(0);
    let t_b = ModelTerm::main(1);
    let t_ab = ModelTerm::interaction2(0, 1);

    for &method in &methods {
        for &criterion in &criteria {
            let res = reduce_model(&tbl_a, &base_a, &cand_a, method, criterion, 0.05, 0.10, true).unwrap();
            assert!(
                is_hierarchical(&res.selected_terms),
                "Case A ({:?}, {:?}) violated hierarchy: {:?}",
                method,
                criterion,
                res.selected_terms
            );
            assert!(
                res.selected_terms.contains(&t_ab),
                "Case A ({:?}, {:?}) dropped significant AB",
                method,
                criterion
            );
            assert!(
                res.selected_terms.contains(&t_a) && res.selected_terms.contains(&t_b),
                "Case A ({:?}, {:?}) failed to preserve hierarchy parent A (or B) for AB! Selected: {:?}",
                method,
                criterion,
                res.selected_terms
            );
        }
    }

    // Confirm without hierarchy, Backward PValue removes non-significant A while keeping AB
    let res_no_hier_a = reduce_model(
        &tbl_a,
        &base_a,
        &cand_a,
        SelectionMethod::Backward,
        SelectionCriterion::PValue,
        0.05,
        0.10,
        false,
    )
    .unwrap();
    assert!(res_no_hier_a.selected_terms.contains(&t_ab));
    assert!(
        !res_no_hier_a.selected_terms.contains(&t_a),
        "Without hierarchy, non-significant A should be dropped"
    );

    // ---- Case B: Quadratic hierarchy (A=0, A^2=-8, B=+4, AB=0, B^2=0 + small noise) on 2-factor CCD ----
    let f2 = vec![
        FactorDef::numeric("A", "A", "", -1.0, 1.0),
        FactorDef::numeric("B", "B", "", -1.0, 1.0),
    ];
    let mut cfg2 = CcdConfig::new(f2, vec![ResponseDef::new("R1", "Y", "")], CcdAlpha::Rotatable, 5);
    cfg2.randomize = false;
    let mut tbl_b = generate_ccd(&cfg2).unwrap();
    let noise13 = [
        0.15, -0.18, 0.11, -0.09, -0.14, 0.16, 0.08, -0.12, 0.19, -0.15, 0.05, -0.11, 0.07,
    ];
    for (i, row) in tbl_b.rows.iter_mut().enumerate() {
        let a = row.factors[0].as_f64().unwrap();
        let b = row.factors[1].as_f64().unwrap();
        row.responses[0] = Some(100.0 + 4.0 * b - 8.0 * a * a + noise13[i]);
    }
    let cand_b = generate_terms_for_order(&tbl_b.factors, ModelOrder::Quadratic);
    let base_b = AnalysisConfig::new(0, cand_b.clone());
    let t_a2 = ModelTerm::quadratic(0);

    for &method in &methods {
        for &criterion in &criteria {
            let res = reduce_model(&tbl_b, &base_b, &cand_b, method, criterion, 0.05, 0.10, true).unwrap();
            assert!(
                is_hierarchical(&res.selected_terms),
                "Case B ({:?}, {:?}) violated hierarchy: {:?}",
                method,
                criterion,
                res.selected_terms
            );
            assert!(
                res.selected_terms.contains(&t_a2),
                "Case B ({:?}, {:?}) dropped significant A^2",
                method,
                criterion
            );
            assert!(
                res.selected_terms.contains(&t_a),
                "Case B ({:?}, {:?}) failed to preserve hierarchy parent A for A^2! Selected: {:?}",
                method,
                criterion,
                res.selected_terms
            );
        }
    }

    let res_no_hier_b = reduce_model(
        &tbl_b,
        &base_b,
        &cand_b,
        SelectionMethod::Backward,
        SelectionCriterion::PValue,
        0.05,
        0.10,
        false,
    )
    .unwrap();
    assert!(res_no_hier_b.selected_terms.contains(&t_a2));
    assert!(
        !res_no_hier_b.selected_terms.contains(&t_a),
        "Without hierarchy, non-significant A should be dropped even when A^2 is significant"
    );

    println!("[Bench 7] All 18 (Method x Criterion) hierarchy tests PASSED (A preserved under AB & A²; dropped when maintain_hierarchy=false)");
}

// ============================================================================
// 8. Full Pre-Experiment Design Evaluation (`evaluate_design`)
// ============================================================================

#[test]
fn bench_8_design_evaluation_fractional_aliases_and_ccd_rotatability() {
    // Part A: 2^(4-1) Fractional Factorial (D = ABC)
    let f4 = vec![
        FactorDef::numeric("A", "A", "", -1.0, 1.0),
        FactorDef::numeric("B", "B", "", -1.0, 1.0),
        FactorDef::numeric("C", "C", "", -1.0, 1.0),
        FactorDef::numeric("D", "D", "", -1.0, 1.0),
    ];
    let meta = fractional_defining_relation(&f4, 1, None).unwrap();
    assert_eq!(meta.resolution, 4);
    assert_eq!(meta.defining_relation, vec!["ABCD".to_string()]);

    let frac_cfg = FractionalFactorialConfig::new(f4, vec![ResponseDef::new("R1", "Y", "")], 1);
    let frac_tbl = generate_fractional_factorial(&frac_cfg).unwrap();
    assert_eq!(frac_tbl.rows.len(), 8);

    // Linear model -> higher-order alias matrix must identify D = ABC, A = BCD, B = ACD, C = ABD
    let lin_terms = generate_terms_for_order(&frac_tbl.factors, ModelOrder::Linear);
    let eval_lin = evaluate_design(&frac_tbl, &EvaluationRequest::new(lin_terms)).unwrap();
    assert_eq!(eval_lin.df_summary.aliased_terms_count, 0);

    let find_alias = |aliases: &[doe_core::evaluation::AliasEntry], term: &str, with: &str| -> bool {
        aliases.iter().any(|e| {
            e.term_label == term
                && e.aliased_with
                    .iter()
                    .any(|(lbl, c)| lbl == with && (c - 1.0).abs() < 1e-6)
        })
    };
    assert!(find_alias(&eval_lin.aliases, "D", "ABC"), "D must alias with ABC");
    assert!(find_alias(&eval_lin.aliases, "A", "BCD"), "A must alias with BCD");
    assert!(find_alias(&eval_lin.aliases, "B", "ACD"), "B must alias with ACD");
    assert!(find_alias(&eval_lin.aliases, "C", "ABD"), "C must alias with ABD");

    // 2FI model -> exact intra-model confounding: CD = AB, BD = AC, BC = AD
    let twofi_terms = generate_terms_for_order(&frac_tbl.factors, ModelOrder::TwoFI);
    let eval_2fi = evaluate_design(&frac_tbl, &EvaluationRequest::new(twofi_terms)).unwrap();
    assert_eq!(eval_2fi.df_summary.aliased_terms_count, 3);
    assert!(find_alias(&eval_2fi.aliases, "CD", "AB"), "CD must alias with AB");
    assert!(find_alias(&eval_2fi.aliases, "BD", "AC"), "BD must alias with AC");
    assert!(find_alias(&eval_2fi.aliases, "BC", "AD"), "BC must alias with AD");

    println!(
        "[Bench 8a] 2^(4-1) (I=ABCD) aliases verified: linear ({:?}), 2FI intra-model ({:?})",
        eval_lin.aliases.iter().map(|a| a.expression.as_str()).collect::<Vec<_>>(),
        eval_2fi.aliases.iter().filter(|a| a.is_in_model).map(|a| a.expression.as_str()).collect::<Vec<_>>()
    );

    // Part B: 2-Factor Rotatable CCD -> FDS monotonicity, SE grid circular rotatability, Color Map symmetry
    let ccd = samples::montgomery_ccd_chemical();
    let quad_terms = generate_terms_for_order(&ccd.factors, ModelOrder::Quadratic);
    let mut eval_req = EvaluationRequest::new(quad_terms);
    eval_req.fds_samples = 2000;
    eval_req.se_grid_resolution = 21; // exact step 0.1 in coded [-1, 1] -> (0.6, 0.8) & (1.0, 0.0) are exact grid points!

    let eval_ccd = evaluate_design(&ccd, &eval_req).unwrap();

    // FDS monotonicity
    assert_eq!(eval_ccd.fds.se_values.len(), 2000);
    for w in eval_ccd.fds.se_values.windows(2) {
        assert!(w[0] <= w[1] + 1e-15, "FDS se_values not monotone");
    }
    for w in eval_ccd.fds.fraction.windows(2) {
        assert!(w[0] < w[1], "FDS fraction not strictly increasing");
    }
    assert!(eval_ccd.fds.min_se <= eval_ccd.fds.median_se);
    assert!(eval_ccd.fds.median_se <= eval_ccd.fds.se_at_80pct);
    assert!(eval_ccd.fds.se_at_80pct <= eval_ccd.fds.max_se);

    // SE Grid Rotatability Symmetry: equal radius r => identical SE!
    let grid = eval_ccd.se_grid.as_ref().expect("2D SE grid");
    assert_eq!(grid.se_grid.len(), 21);
    assert_eq!(grid.se_grid[0].len(), 21);

    // 1. Quadrant & transpose symmetry across every grid point
    for iy in 0..21 {
        for ix in 0..21 {
            let v = grid.se_grid[iy][ix];
            assert_close(v, grid.se_grid[iy][20 - ix], 1e-12, "SE X-reflection symmetry");
            assert_close(v, grid.se_grid[20 - iy][ix], 1e-12, "SE Y-reflection symmetry");
            assert_close(v, grid.se_grid[ix][iy], 1e-12, "SE diagonal swap symmetry");
        }
    }
    // 2. True Circular Rotatability at r = 1.0:
    // Coded grid index = round((coded + 1.0) * 10):
    //   (1.0, 0.0) -> (ix=20, iy=10)
    //   (0.0, 1.0) -> (ix=10, iy=20)
    //   (0.8, 0.6) -> (ix=18, iy=16)  since 0.8^2 + 0.6^2 = 1.00 exactly!
    //   (0.6, 0.8) -> (ix=16, iy=18)
    //   (-0.6, 0.8)-> (ix=4,  iy=18)
    //   (-0.8,-0.6)-> (ix=2,  iy=4)
    let se_r1_axis_x = grid.se_grid[10][20];
    let se_r1_axis_y = grid.se_grid[20][10];
    let se_r1_345_a = grid.se_grid[16][18];
    let se_r1_345_b = grid.se_grid[18][16];
    let se_r1_345_c = grid.se_grid[18][4];
    let se_r1_345_d = grid.se_grid[4][2];
    // Analytical rotatable variance at r=1: v(1) = 0.2 - 0.075*1 + 0.14375*1 = 0.26875 -> SE = sqrt(0.26875)
    let se_r1_exact = (0.26875_f64).sqrt();
    for (name, val) in [
        ("(1.0, 0.0)", se_r1_axis_x),
        ("(0.0, 1.0)", se_r1_axis_y),
        ("(0.8, 0.6)", se_r1_345_a),
        ("(0.6, 0.8)", se_r1_345_b),
        ("(-0.6, 0.8)", se_r1_345_c),
        ("(-0.8, -0.6)", se_r1_345_d),
    ] {
        assert_close(val, se_r1_exact, 1e-11, &format!("Rotatable SE at r=1 {}", name));
    }

    // Color Map of Correlations: exact symmetry, unit diagonal, exact analytical corr(A^2, B^2) = -3/23
    let cmap = &eval_ccd.correlation_map;
    let m = cmap.labels.len();
    assert_eq!(m, 5);
    for i in 0..m {
        assert_close(cmap.matrix[i][i], 1.0, 1e-13, "ColorMap unit diagonal");
        assert_close(cmap.abs_matrix[i][i], 1.0, 1e-13, "ColorMap abs unit diagonal");
        for j in 0..m {
            assert_close(cmap.matrix[i][j], cmap.matrix[j][i], 1e-14, "ColorMap symmetry");
            assert_close(cmap.abs_matrix[i][j], cmap.matrix[i][j].abs(), 1e-14, "ColorMap abs");
        }
    }
    assert_close(cmap.matrix[3][4], -3.0 / 23.0, 1e-10, "corr(A^2, B^2) == -3/23");

    println!(
        "[Bench 8b] Rotatable CCD Eval: FDS [min={:.4}, med={:.4}, 80%={:.4}, max={:.4}]; SE(r=1)={:.8} exact across (1,0),(0,1),(0.8,0.6),(0.6,0.8); corr(A²,B²)={:.6}",
        eval_ccd.fds.min_se,
        eval_ccd.fds.median_se,
        eval_ccd.fds.se_at_80pct,
        eval_ccd.fds.max_se,
        se_r1_axis_x,
        cmap.matrix[3][4]
    );
}

// ============================================================================
// 9. End-to-End I/O Pipeline (.doex JSON, CSV/Excel TSV, .dxpx XML -> ANOVA)
// ============================================================================

#[test]
fn bench_9_io_pipeline_doex_csv_tsv_and_dxpx_anova_parity() {
    let orig = samples::montgomery_ccd_chemical();
    let quad_terms = generate_terms_for_order(&orig.factors, ModelOrder::Quadratic);
    let orig_cfg = AnalysisConfig::new(0, quad_terms.clone());
    let orig_anova = analyze_anova(&orig, &orig_cfg).unwrap();

    // ---- 9a. `.doex` JSON round-trip ----
    let doex_json = save_doex_string(&orig, &[orig_cfg.clone()]);
    let loaded = load_doex_string(&doex_json).unwrap();
    assert_eq!(loaded.version, "1.0");
    assert_eq!(loaded.design.rows.len(), orig.rows.len());
    assert_eq!(loaded.analyses.len(), 1);
    let json_anova = analyze_anova(&loaded.design, &loaded.analyses[0]).unwrap();
    assert_close(
        json_anova.model_row.f_value.unwrap(),
        orig_anova.model_row.f_value.unwrap(),
        1e-12,
        ".doex JSON ANOVA F",
    );
    assert_close(
        json_anova.fit_stats.r_squared,
        orig_anova.fit_stats.r_squared,
        1e-12,
        ".doex JSON ANOVA R^2",
    );
    assert_close(
        json_anova.fit_stats.pred_r_squared,
        orig_anova.fit_stats.pred_r_squared,
        1e-12,
        ".doex JSON ANOVA Pred R^2",
    );

    // ---- 9b. CSV & Excel TSV export -> parse -> re-import -> ANOVA ----
    let exported_csv = design_table_to_csv(&orig, ',');
    let exported_tsv = design_table_to_csv(&orig, '\t');
    assert_eq!(detect_delimiter(&exported_csv), ',');
    assert_eq!(detect_delimiter(&exported_tsv), '\t');

    let csv_mat = parse_delimited(&exported_csv, ',');
    let tsv_mat = parse_clipboard_matrix(&exported_tsv);
    assert_eq!(csv_mat.len(), 14); // header + 13 runs
    assert_eq!(tsv_mat.len(), 14);
    assert_eq!(
        csv_mat[0],
        vec![
            "Std",
            "Run",
            "Block",
            "PointType",
            "Time",
            "Temperature",
            "Yield",
            "Viscosity",
            "Molecular Weight",
            "Ignored",
            "Note"
        ]
    );

    // Project exported factor & response columns (cols 4..9) into standalone CSV & TSV for HistoricalData re-import
    let flat_csv: String = csv_mat
        .iter()
        .map(|row| row[4..9].join(","))
        .collect::<Vec<_>>()
        .join("\n");
    let flat_tsv: String = tsv_mat
        .iter()
        .map(|row| row[4..9].join("\t"))
        .collect::<Vec<_>>()
        .join("\n");

    for (fmt_label, payload) in [("CSV", flat_csv.as_str()), ("Excel TSV", flat_tsv.as_str())] {
        let reimp = design_table_from_delimited(payload, "CCD Reimport", &[2, 3, 4]).unwrap();
        assert_eq!(reimp.kind, DesignKind::HistoricalData);
        assert_eq!(reimp.factors.len(), 2);
        assert_eq!(reimp.responses.len(), 3);
        assert_eq!(reimp.rows.len(), 13);

        let reimp_terms = generate_terms_for_order(&reimp.factors, ModelOrder::Quadratic);
        let reimp_anova = analyze_anova(&reimp, &AnalysisConfig::new(0, reimp_terms)).unwrap();
        assert_close(
            reimp_anova.model_row.f_value.unwrap(),
            orig_anova.model_row.f_value.unwrap(),
            1e-10,
            &format!("{} reimport ANOVA F", fmt_label),
        );
        assert_close(
            reimp_anova.fit_stats.r_squared,
            orig_anova.fit_stats.r_squared,
            1e-10,
            &format!("{} reimport ANOVA R^2", fmt_label),
        );
        assert_close(
            reimp_anova.lack_of_fit_row.as_ref().unwrap().f_value.unwrap(),
            orig_anova.lack_of_fit_row.as_ref().unwrap().f_value.unwrap(),
            1e-10,
            &format!("{} reimport LOF F", fmt_label),
        );
    }

    // ---- 9c. Realistic `.dxpx` XML -> import_dxpx -> analyze_anova + compute_diagnostics ----
    // Full 13-run Montgomery CCD in Stat-Ease Design-Expert XML format plus 1 ignored contaminated run.
    let mut run_xml = String::new();
    for row in &orig.rows {
        let t = row.factors[0].as_f64().unwrap();
        let u = row.factors[1].as_f64().unwrap();
        let y1 = row.responses[0].unwrap();
        let y2 = row.responses[1].unwrap();
        let y3 = row.responses[2].unwrap();
        run_xml.push_str(&format!(
            r#"      <Run std="{}" run="{}" block="Block 1" pointType="{}" ignored="false">
        <Factors>
          <Factor id="A">{:.15}</Factor>
          <Factor id="B">{:.15}</Factor>
        </Factors>
        <Responses>
          <Response id="R1">{}</Response>
          <Response id="R2">{}</Response>
          <Response id="R3">{}</Response>
        </Responses>
      </Run>
"#,
            row.std_order,
            row.run_order,
            row.point_type.as_str(),
            t,
            u,
            y1,
            y2,
            y3
        ));
    }
    // Add an ignored outlier run to verify ignored-row filtering in .dxpx -> ANOVA
    run_xml.push_str(
        r#"      <Run std="14" run="14" block="Block 1" pointType="Center" ignored="true" note="reactor trip">
        <Factors>
          <Factor id="A">85.0</Factor>
          <Factor id="B">175.0</Factor>
        </Factors>
        <Responses>
          <Response id="R1">12.3</Response>
          <Response id="R2">NA</Response>
          <Response id="R3">9999</Response>
        </Responses>
      </Run>
"#,
    );

    let dxpx_xml = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<DesignExpert version="13.0">
  <Design name="Montgomery Ex 11.1 DXPX" designType="Central Composite" notes="Imported from Stat-Ease DX13">
    <Factors>
      <Factor id="A" name="Time" units="min" type="Numeric" low="80" high="90" />
      <Factor id="B" name="Temperature" units="&deg;F" type="Numeric" low="170" high="180" />
    </Factors>
    <Responses>
      <Response id="R1" name="Yield" units="%" />
      <Response id="R2" name="Viscosity" units="cP" />
      <Response id="R3" name="Molecular Weight" units="g/mol" />
    </Responses>
    <Runs>
{}    </Runs>
  </Design>
</DesignExpert>"#,
        run_xml
    );

    let dxpx_tbl = import_dxpx(&dxpx_xml).unwrap();
    assert_eq!(dxpx_tbl.name, "Montgomery Ex 11.1 DXPX");
    assert_eq!(dxpx_tbl.kind, DesignKind::CentralComposite);
    assert_eq!(dxpx_tbl.factors.len(), 2);
    assert_eq!(dxpx_tbl.factors[1].units, "°F");
    assert_eq!(dxpx_tbl.responses.len(), 3);
    assert_eq!(dxpx_tbl.rows.len(), 14);
    assert!(dxpx_tbl.rows[13].ignored);
    assert_eq!(dxpx_tbl.rows[13].point_type, PointType::Center);

    let dxpx_terms = generate_terms_for_order(&dxpx_tbl.factors, ModelOrder::Quadratic);
    let dxpx_cfg = AnalysisConfig::new(0, dxpx_terms);
    let dxpx_anova = analyze_anova(&dxpx_tbl, &dxpx_cfg).unwrap();
    let dxpx_diag = compute_diagnostics(&dxpx_tbl, &dxpx_cfg).unwrap();

    assert_eq!(dxpx_anova.n_obs, 13);
    assert_close(
        dxpx_anova.model_row.f_value.unwrap(),
        orig_anova.model_row.f_value.unwrap(),
        1e-10,
        ".dxpx ANOVA F",
    );
    assert_close(
        dxpx_anova.fit_stats.r_squared,
        orig_anova.fit_stats.r_squared,
        1e-10,
        ".dxpx ANOVA R^2",
    );
    assert_eq!(dxpx_diag.n, 13);
    assert_eq!(dxpx_diag.rank, 6);
    let sum_lev: f64 = dxpx_diag.rows.iter().map(|r| r.leverage).sum();
    let sum_res: f64 = dxpx_diag.rows.iter().map(|r| r.residual).sum();
    assert_close(sum_lev, 6.0, 1e-11, ".dxpx diagnostics sum(leverages)");
    assert_close(sum_res, 0.0, 1e-11, ".dxpx diagnostics sum(residuals)");

    println!(
        "[Bench 9] I/O Parity (.doex / CSV / TSV / .dxpx): F={:.8} (orig {:.8}), R2={:.10} (orig {:.10})",
        dxpx_anova.model_row.f_value.unwrap(),
        orig_anova.model_row.f_value.unwrap(),
        dxpx_anova.fit_stats.r_squared,
        orig_anova.fit_stats.r_squared
    );
}

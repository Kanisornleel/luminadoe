# LuminaDOE IPC / HTTP API Contract (v1.0)

Every command is exposed identically via:
- **Local Dev/Linux Bridge (`doe_bridge`):** `POST /api/<command>` with JSON request body -> JSON response `{ "ok": true, "data": ... }` or `{ "ok": false, "error": "..." }`.
- **Native Windows Tauri v2 (`src-tauri`):** `window.__TAURI__.core.invoke("<command>", { payloadJson: JSON.stringify(req) })` returning JSON string of the exact same `{ "ok": true, "data": ... }` envelope.

> **Important:** All `NaN`/`Infinity` floats serialize to JSON `null`. Arrays of grids use row-major `grid[iy][ix]` matching `y_values[iy]` and `x_values[ix]`.

---

## Common JSON Schemas

### `DesignTable`
```json
{
  "name": "Montgomery Ex. 11.1",
  "kind": "CentralComposite",
  "notes": "",
  "factors": [
    { "id": "A", "name": "Time", "units": "min", "type": "Numeric", "low": 80.0, "high": 90.0 },
    { "id": "B", "name": "Catalyst", "units": "", "type": "Categoric", "levels": ["Cat1", "Cat2"] }
  ],
  "responses": [
    { "id": "R1", "name": "Yield", "units": "%" }
  ],
  "rows": [
    {
      "std_order": 1, "run_order": 1, "block": 1, "point_type": "Factorial",
      "factors": [80.0, "Cat1"],
      "responses": [78.8],
      "ignored": false, "note": ""
    }
  ]
}
```
- `kind`: `"TwoLevelFactorial" | "FractionalFactorial" | "PlackettBurman" | "GeneralFactorial" | "CentralComposite" | "BoxBehnken" | "DefinitiveScreening" | "DOptimal" | "HistoricalData"`
- `point_type`: `"Factorial" | "Axial" | "Center" | "Vertex" | "Edge" | "Custom"`

### `ModelTerm`
`powers: [[factor_idx, exponent], ...]` (e.g. `[[0, 1]]` for A, `[[0, 1], [1, 1]]` for AB, `[[0, 2]]` for A²).

### `TransformSpec`
```json
{ "type": "None" }
{ "type": "Sqrt", "k": 0.0 }
{ "type": "NaturalLog", "k": 0.0 }
{ "type": "Log10", "k": 0.0 }
{ "type": "InverseSqrt", "k": 0.0 }
{ "type": "Inverse", "k": 0.0 }
{ "type": "Power", "lambda": 0.5, "k": 0.0 }
{ "type": "Logit", "lower": 0.0, "upper": 100.0 }
{ "type": "ArcSinSqrt", "k": 0.0 }
```

### `AnalysisConfig`
```json
{
  "response_index": 0,
  "transform": { "type": "None" },
  "terms": [[[0, 1]], [[1, 1]], [[0, 1], [1, 1]], [[0, 2]], [[1, 2]]],
  "include_blocks": true,
  "include_curvature": false,
  "ss_type": "TypeIII",
  "alpha": 0.05
}
```

### `ReportOptions` (Optional for `export_text` `"html_report"` and `export_binary_base64` `"docx"`)
```json
{
  "author": "Dr. Jane Doe",
  "organization": "Process Engineering Lab",
  "include_summary": true,
  "include_run_table": true,
  "include_anova": true,
  "include_equations": true,
  "include_alerts": true,
  "include_charts": true,
  "charts": [
    {
      "title": "Response Surface Contour",
      "caption": "Figure 1: Predicted Yield contour vs. Time and Temperature.",
      "png_base64": "data:image/png;base64,iVBORw0KGgo..."
    }
  ]
}
```
- When `report_options` is omitted or `null`, all `include_*` flags default to `true` and `charts` defaults to `[]`.
- `png_base64` accepts either raw RFC 4648 Base64 or a Data URL prefixed with `data:image/png;base64,` (any `...;base64,` prefix is stripped automatically before decoding).

### `VarianceHomogeneityReport` (Attached as `variance_test` in `PostHocReport`)
```json
{
  "num_groups": 4,
  "levene_bf_f": 0.1959,
  "levene_bf_df1": 3.0,
  "levene_bf_df2": 16.0,
  "levene_bf_p": 0.8977,
  "bartlett_chi2": 0.4335,
  "bartlett_df": 3.0,
  "bartlett_p": 0.9332,
  "equal_variances_assumed": true,
  "message_en": "...",
  "message_th": "..."
}
```

---

## Commands

1. **`list_samples`** (Req: `{}`) -> `[{ "id": "montgomery_ccd_chemical", "title": "...", "kind": "...", "factors": 2, "runs": 13, "responses": 3, "description_en": "...", "description_th": "..." }, ...]`
   - Built-in sample IDs: `montgomery_ccd_chemical`, `montgomery_2k_filtration`, `montgomery_2k_center_yield`, `one_way_etch_rate`, `box_behnken_3factor`, `dsd_bioprocess_screening` (5-factor Definitive Screening Design, 15 runs, Bioprocess Titer).
2. **`load_sample`** (Req: `{ "sample_id": "montgomery_ccd_chemical" }`) -> `DesignTable`
3. **`generate_design`** (Req: `{ "kind": "...", "params": { ... } }`) -> `DesignTable`
   - `TwoLevelFactorial`: `{ name, factors, responses, center_points_per_block, replicates, num_blocks, randomize, seed }`
   - `FractionalFactorial`: `{ name, factors, responses, fraction_p, custom_generators?, center_points, replicates, randomize, seed }`
   - `PlackettBurman`: `{ name, factors, responses, num_runs, center_points, replicates, randomize, seed }`
   - `GeneralFactorial`: `{ name, factors: [{ id, name, units, type: "Numeric"|"Categoric", levels: [...] }], responses, replicates, num_blocks, randomize, seed }`
   - `CentralComposite`: `{ name, factors, responses, alpha_mode: "Rotatable"|"FaceCentered"|"Spherical"|"OrthogonalQuadratic"|"Custom", custom_alpha?, half_fraction, center_points_factorial, center_points_axial, blocks, randomize, seed }`
   - `BoxBehnken`: `{ name, factors, responses, center_points, blocks, randomize, seed }`
   - `DefinitiveScreening` (aliases: `"definitive_screening"`, `"DSD"`): `{ name, factors, responses, extra_center_points (default 0), blocks (default 1), randomize (default true), seed }`
   - `DOptimal` (alias: `"d_optimal"`): `{ name, factors, responses, model_order (default "Quadratic"), num_runs (default 0 -> p + 5), center_points (default 0), num_starts (default 16), randomize (default true), seed }`
   - `HistoricalData`: `{ name, factors, responses, rows, notes }`
4. **`augment_design`** (Req: `{ "table": DesignTable, "mode": "FoldOverAll"|"FoldOverSingle"|"AddAxialToCcd"|"AddCenterPoints"|"ReplicateRuns", "factor_index": 0, "alpha_mode": "Rotatable"|"FaceCentered"|"Spherical"|"OrthogonalQuadratic"|"Custom", "alpha_value": 1.41421356, "center_points": 2, "count": 3, "copies": 1, "new_block": true, "randomize_new_runs": true, "seed": null }`) -> `DesignTable`
   - Also accepts snake_case mode aliases: `fold_over_all`, `fold_over_single`, `add_axial_to_ccd`, `add_center_points`, `replicate_runs`.
   - Preserves 100% of existing rows, measured responses, and metadata untouched; appends augmented runs (upgrading `kind` to `"CentralComposite"` on `AddAxialToCcd`).
5. **`generate_terms`** (Req: `{ "factors": [...], "order": "Mean"|"Linear"|"2FI"|"Quadratic"|"Cubic" }`) -> `{ "terms": [...], "labels": [...] }`
6. **`evaluate_design`** (Req: `{ "table": DesignTable, "terms": [...], "include_blocks": true, "alpha": 0.05, "signal_to_noise": 2.0, "fds_samples": 1500, "se_grid_factors": [0, 1] | null, "se_grid_resolution": 25, "held_values": [...] }`) -> `DesignEvaluationReport`
7. **`fit_summary`** (Req: `{ "table": DesignTable, "response_index": 0, "transform": TransformSpec, "include_blocks": true }`) -> `FitSummary`
8. **`analyze_anova`** (Req: `{ "table": DesignTable, "config": AnalysisConfig }`) -> `AnovaReport`
9. **`factorial_effects`** (Req: `{ "table": DesignTable, "response_index": 0, "transform": TransformSpec, "include_blocks": true, "max_order": 4 }`) -> `FactorialEffectsReport`
10. **`reduce_model`** (Req: `{ "table": DesignTable, "base_config": AnalysisConfig, "candidate_terms": [...], "method": "Backward"|"Forward"|"Stepwise"|"Manual", "criterion": "PValue"|"AICc"|"BIC", "p_enter": 0.05, "p_remove": 0.10, "maintain_hierarchy": true }`) -> `ModelReductionResult`
11. **`post_hoc`** (Req: `{ "table": DesignTable, "config": AnalysisConfig, "factor_index": 0, "method": "TukeyHsd"|"FisherLsd"|"Bonferroni"|"Dunnett"|"GamesHowell", "control_level": "160" | null }`) -> `PostHocReport`
    - Also accepts aliases `"dunnett"`, `"games_howell"`, `"games-howell"`.
    - `control_level` is optional (used by `"Dunnett"`; `null` or empty string defaults to the first active level).
    - Response `PostHocReport` includes `control_level: string | null` and `variance_test: VarianceHomogeneityReport | null` (Brown-Forsythe Levene's & Bartlett's homogeneity of variance diagnostics).
12. **`compute_box_cox`** (Req: `{ "table": DesignTable, "config": AnalysisConfig, "constant_k": 0.0 }`) -> `BoxCoxResult`
13. **`compute_diagnostics`** (Req: `{ "table": DesignTable, "config": AnalysisConfig }`) -> `DiagnosticsReport`
14. **`model_graphs`** (Req: `{ "table": DesignTable, "config": AnalysisConfig, "graph_type": "OneFactor"|"Interaction"|"Perturbation"|"Cube"|"Surface", "factor_x": 0, "factor_y": 1, "factor_z": 2, "held_values": [...], "resolution": 35, "alpha": 0.05 }`) -> corresponding graph JSON (`OneFactorGraph`, `InteractionGraph`, `PerturbationGraph`, `CubePlotData`, or `SurfaceGridData`)
15. **`point_prediction`** (Req: `{ "table": DesignTable, "config": AnalysisConfig, "factor_values": [...], "n_confirm": 1, "alpha": 0.05, "ti_proportion": 0.99 }`) -> `PointPredictionResult`
16. **`evaluate_confirmation`** (Req: `{ "table": DesignTable, "config": AnalysisConfig, "factor_values": [...], "observed_runs": [79.5, 80.1], "alpha": 0.05 }`) -> `ConfirmationResult`
17. **`numerical_optimization`** (Req: `{ "table": DesignTable, "configs": [AnalysisConfig, ...], "factor_goals": [...], "response_goals": [...], "num_starts": 40, "max_solutions": 20 }`) -> `NumericalOptResult`
18. **`desirability_grid`** (Req: `{ "table": DesignTable, "configs": [...], "factor_goals": [...], "response_goals": [...], "factor_x": 0, "factor_y": 1, "held_values": [...], "res_x": 35, "res_y": 35 }`) -> `DesirabilityGrid`
19. **`overlay_grid`** (Req: `{ "table": DesignTable, "configs": [...], "criteria": [{ "response_index": 0, "lower": 79.0, "upper": null }], "factor_x": 0, "factor_y": 1, "held_values": [...], "res_x": 41, "res_y": 41 }`) -> `OverlayGridResult`
20. **`import_text`** (Req: `{ "format": "doex"|"csv"|"exported_csv"|"dxpx", "content": "...", "name": "...", "response_cols": [2], "num_responses": 1 }`) -> `{ "design": DesignTable, "analyses": [AnalysisConfig, ...] }`
21. **`export_text`** (Req: `{ "format": "doex"|"csv"|"tsv"|"html_report", "table": DesignTable, "analyses": [AnalysisConfig, ...], "lang": "en"|"th", "report_options": ReportOptions | null }`) -> `{ "filename": "...", "mime": "...", "content": "..." }`
22. **`import_xlsx_base64`** (Req: `{ "base64": "...", "name": "...", "response_cols": [2] | null }`) -> `{ "design": DesignTable, "headers": [...], "preview_rows": [...] }`
23. **`export_binary_base64`** (Req: `{ "format": "xlsx"|"docx", "table": DesignTable, "analyses": [AnalysisConfig, ...], "lang": "en"|"th", "report_options": ReportOptions | null }`) -> `{ "filename": "...", "mime": "...", "base64": "..." }`
24. **`health`** (Req: `{}`) -> `{ "engine": "LuminaDOE doe_core", "version": "0.1.0", "mode": "bridge"|"tauri" }`

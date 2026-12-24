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
- `kind`: `"TwoLevelFactorial" | "FractionalFactorial" | "PlackettBurman" | "GeneralFactorial" | "CentralComposite" | "BoxBehnken" | "HistoricalData"`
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

---

## Commands

1. **`list_samples`** (Req: `{}`) -> `[{ "id": "montgomery_ccd_chemical", "title": "...", "kind": "...", "factors": 2, "runs": 13, "responses": 3, "description_en": "...", "description_th": "..." }, ...]`
2. **`load_sample`** (Req: `{ "sample_id": "montgomery_ccd_chemical" }`) -> `DesignTable`
3. **`generate_design`** (Req: `{ "kind": "...", "params": { ... } }`) -> `DesignTable`
   - `TwoLevelFactorial`: `{ name, factors, responses, center_points_per_block, replicates, num_blocks, randomize, seed }`
   - `FractionalFactorial`: `{ name, factors, responses, fraction_p, custom_generators?, center_points, replicates, randomize, seed }`
   - `PlackettBurman`: `{ name, factors, responses, num_runs, center_points, replicates, randomize, seed }`
   - `GeneralFactorial`: `{ name, factors: [{ id, name, units, type: "Numeric"|"Categoric", levels: [...] }], responses, replicates, num_blocks, randomize, seed }`
   - `CentralComposite`: `{ name, factors, responses, alpha_mode: "Rotatable"|"FaceCentered"|"Spherical"|"OrthogonalQuadratic"|"Custom", custom_alpha?, half_fraction, center_points_factorial, center_points_axial, blocks, randomize, seed }`
   - `BoxBehnken`: `{ name, factors, responses, center_points, blocks, randomize, seed }`
   - `HistoricalData`: `{ name, factors, responses, rows, notes }`
4. **`generate_terms`** (Req: `{ "factors": [...], "order": "Mean"|"Linear"|"2FI"|"Quadratic"|"Cubic" }`) -> `{ "terms": [...], "labels": [...] }`
5. **`evaluate_design`** (Req: `{ "table": DesignTable, "terms": [...], "include_blocks": true, "alpha": 0.05, "signal_to_noise": 2.0, "fds_samples": 1500, "se_grid_factors": [0, 1] | null, "se_grid_resolution": 25, "held_values": [...] }`) -> `DesignEvaluationReport`
6. **`fit_summary`** (Req: `{ "table": DesignTable, "response_index": 0, "transform": TransformSpec, "include_blocks": true }`) -> `FitSummary`
7. **`analyze_anova`** (Req: `{ "table": DesignTable, "config": AnalysisConfig }`) -> `AnovaReport`
8. **`factorial_effects`** (Req: `{ "table": DesignTable, "response_index": 0, "transform": TransformSpec, "include_blocks": true, "max_order": 4 }`) -> `FactorialEffectsReport`
9. **`reduce_model`** (Req: `{ "table": DesignTable, "base_config": AnalysisConfig, "candidate_terms": [...], "method": "Backward"|"Forward"|"Stepwise"|"Manual", "criterion": "PValue"|"AICc"|"BIC", "p_enter": 0.05, "p_remove": 0.10, "maintain_hierarchy": true }`) -> `ModelReductionResult`
10. **`post_hoc`** (Req: `{ "table": DesignTable, "config": AnalysisConfig, "factor_index": 0, "method": "TukeyHsd"|"FisherLsd"|"Bonferroni" }`) -> `PostHocReport`
11. **`compute_box_cox`** (Req: `{ "table": DesignTable, "config": AnalysisConfig, "constant_k": 0.0 }`) -> `BoxCoxResult`
12. **`compute_diagnostics`** (Req: `{ "table": DesignTable, "config": AnalysisConfig }`) -> `DiagnosticsReport`
13. **`model_graphs`** (Req: `{ "table": DesignTable, "config": AnalysisConfig, "graph_type": "OneFactor"|"Interaction"|"Perturbation"|"Cube"|"Surface", "factor_x": 0, "factor_y": 1, "factor_z": 2, "held_values": [...], "resolution": 35, "alpha": 0.05 }`) -> corresponding graph JSON (`OneFactorGraph`, `InteractionGraph`, `PerturbationGraph`, `CubePlotData`, or `SurfaceGridData`)
14. **`point_prediction`** (Req: `{ "table": DesignTable, "config": AnalysisConfig, "factor_values": [...], "n_confirm": 1, "alpha": 0.05, "ti_proportion": 0.99 }`) -> `PointPredictionResult`
15. **`evaluate_confirmation`** (Req: `{ "table": DesignTable, "config": AnalysisConfig, "factor_values": [...], "observed_runs": [79.5, 80.1], "alpha": 0.05 }`) -> `ConfirmationResult`
16. **`numerical_optimization`** (Req: `{ "table": DesignTable, "configs": [AnalysisConfig, ...], "factor_goals": [...], "response_goals": [...], "num_starts": 40, "max_solutions": 20 }`) -> `NumericalOptResult`
17. **`desirability_grid`** (Req: `{ "table": DesignTable, "configs": [...], "factor_goals": [...], "response_goals": [...], "factor_x": 0, "factor_y": 1, "held_values": [...], "res_x": 35, "res_y": 35 }`) -> `DesirabilityGrid`
18. **`overlay_grid`** (Req: `{ "table": DesignTable, "configs": [...], "criteria": [{ "response_index": 0, "lower": 79.0, "upper": null }], "factor_x": 0, "factor_y": 1, "held_values": [...], "res_x": 41, "res_y": 41 }`) -> `OverlayGridResult`
19. **`import_text`** (Req: `{ "format": "doex"|"csv"|"exported_csv"|"dxpx", "content": "...", "name": "...", "response_cols": [2], "num_responses": 1 }`) -> `{ "design": DesignTable, "analyses": [AnalysisConfig, ...] }`
20. **`export_text`** (Req: `{ "format": "doex"|"csv"|"tsv"|"html_report", "table": DesignTable, "analyses": [AnalysisConfig, ...], "lang": "en"|"th" }`) -> `{ "filename": "...", "mime": "...", "content": "..." }`
21. **`import_xlsx_base64`** (Req: `{ "base64": "...", "name": "...", "response_cols": [2] | null }`) -> `{ "design": DesignTable, "headers": [...], "preview_rows": [...] }`
22. **`export_binary_base64`** (Req: `{ "format": "xlsx"|"docx", "table": DesignTable, "analyses": [AnalysisConfig, ...], "lang": "en"|"th" }`) -> `{ "filename": "...", "mime": "...", "base64": "..." }`
23. **`health`** (Req: `{}`) -> `{ "engine": "LuminaDOE doe_core", "version": "0.1.0", "mode": "bridge"|"tauri" }`

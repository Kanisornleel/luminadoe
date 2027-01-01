# LuminaDOE — Native DOE, ANOVA & Response Surface Studio

**LuminaDOE** is a fast, 100% offline-first native desktop workbench for **Design of Experiments (DOE)**, **Type III ANOVA**, **Response Surface Methodology (RSM)**, **Multi-Response Desirability Optimization**, and **Publication-Grade 2D/3D Scientific Plotting** — engineered in pure Rust for mathematical parity with Stat-Ease Design-Expert and styled with a **Real-Optical Liquid Glass UI** (Light Crystal / Dark Obsidian / Crisp Scientific Flat) + full **English / Thai (`EN / TH`)** bilingual support.

**LuminaDOE** คือโปรแกรมวิเคราะห์ **ANOVA และออกแบบการทดลอง (DOE / RSM)** แบบ Native ออฟไลน์ 100% เขียนเอนจินคำนวณด้วย **Pure Rust (Zero External Dependencies)** ให้ค่าสถิติตรงตามมาตรฐาน Design-Expert / Montgomery พร้อมหน้าตา **Real-Optical Liquid Glass UI**, กราฟ **WebGL2 3D Surface & 2D Contour**, และรองรับ 2 ภาษา **EN / TH** พร้อมกล่องช่วยตีความผลทางสถิติภาษาไทย

---

## Key Capabilities / ความสามารถหลัก

- **Experimental Design Creation & Augmentation (`Design Builder`):**
  - **Response Surface & Optimal (RSM):** Central Composite Design (CCD — Rotatable, Face-Centered, Spherical, Orthogonal Quadratic, Custom $\alpha$, Half-Fraction, 1–2 Blocks), Box-Behnken Design ($k = 3..7$ with orthogonal blocking), **Definitive Screening Design** ($k = 3..12$, Jones-Nachtsheim Conference-Matrix), **D-Optimal Coordinate Exchange** (mixed numeric/categoric factors, Linear / 2FI / Quadratic), Historical Data
  - **Factorial & Classical ANOVA:** $2^k$ Full Factorial, $2^{k-p}$ Minimum-Aberration Fractional Factorial (26 catalog designs $k = 3..10$ + custom generators), Plackett-Burman ($N = 12, 16, 20, 24$), General Multilevel Factorial (One-Way / Two-Way / Multi-Way ANOVA)
  - **Augment Design (Sequential Experimentation):** Fold-Over (all factors or single factor) & Add Axial Points to CCD (with automatic Block 2 assignment, preserving Block 1 responses & Undo support)
  - Numeric + Categoric factors, Blocking, Center Points, Multiple Responses, and built-in **Montgomery Textbook & Bioprocess DSD Samples**
- **Pre-Experiment Design Evaluation (`Evaluation`):**
  - Degrees of Freedom breakdown (Model, Block, Residual, Lack of Fit, Pure Error)
  - Exact Alias Structure, VIF / $R_i^2$, Statistical Power ($\Delta/\sigma$, noncentral $F$), Color Map of Correlations, Fraction of Design Space (FDS) curve, and 2D/3D Standard Error of Design surfaces
- **Full 7-Step Analysis Workflow (`Analysis`):**
  - `Configure` (Type III / II / I SS, $\alpha$, Block SS separation, Curvature test)
  - `Transform` (9 transforms + constant $k$ + **Box-Cox Plot** with 95% CI & 1-click recommendation)
  - `Fit Summary` (Sequential Model SS, Lack of Fit Tests, Model Summary Statistics, `Suggested` / `Aliased` flags)
  - `Model` (Process Order, clickable term chips, **Half-Normal & Pareto Charts** with Lenth ME/SME, **Auto Model Reduction** Backward / Forward / Stepwise by p-value / AICc / BIC with strict **Hierarchy** enforcement)
  - `ANOVA` (Full ANOVA table, Fit Statistics [$R^2$, Adj $R^2$, Pred $R^2$, PRESS, Adeq Precision, C.V.%], Coded Coefficients with 95% CI & VIF, Coded & Actual Equations, **Brown-Forsythe Levene's & Bartlett's Equal Variance Tests**, **Post-Hoc Tukey HSD / Fisher LSD / Bonferroni / Dunnett's vs. Control / Games-Howell** with Compact Letter Display `a, b, c`, and bilingual EN/TH Smart Interpretation Alerts)
  - `Diagnostics` (All 9 diagnostic plots: Normal Plot, Externally Studentized Residuals vs Predicted/Run/Factor, Predicted vs Actual, Box-Cox, Cook's Distance, Leverage, DFFITS / DFBETAS)
  - `Model Graphs` (One Factor w/ CI & LSD, Interaction, Perturbation, Cube, Marching Squares **2D Contour** w/ clickable prediction flags, and **WebGL2 3D Surface** w/ floor contour projection & live Factors Tool sliders)
- **Optimization & Post-Analysis:**
  - **Numerical Optimization:** Multi-response Derringer-Suich Desirability (`Maximize`, `Minimize`, `Target`, `In Range`, `Equal To`), Ranked Solutions, Ramps View, Bar Graph, 2D/3D Desirability
  - **Graphical Optimization:** Overlay Sweet Spot plot with shaded infeasible regions & boundary contours
  - **Post-Analysis:** Point Prediction (Predicted Mean & Median, SE Mean/Pred, 95% CI / PI / TI) & Confirmation Run Testing (`PASS` / `FAIL` vs 95% PI on transformed scale)
- **Data I/O & Publication Export:**
  - Native `.doex` project files (with Windows file association & `Ctrl+S`), Design-Expert `.dxpx` XML import, Excel `.xlsx` import & multi-sheet export, `.csv` / `.tsv` + direct Excel `Ctrl+V` paste & Drag-and-Drop import
  - **Publication Report Builder:** Native Word `.docx` & Print-Ready `.html`/PDF reports (EN/TH) with customizable sections, Author/Organization metadata, and **embedded high-DPI PNG charts** (Normal Plot, Residuals vs. Predicted, Box-Cox, 2D Contour), plus `Copy Table (Word / Excel)` and clean white **SVG Vector** & **PNG 300 / 600 DPI** chart exports via native Windows Save As dialog

---

## Architecture / สถาปัตยกรรม

```text
luminadoe/
├── crates/
│   ├── doe_core/       # Pure-Rust zero-dependency statistical, DOE, ANOVA & OOXML (.xlsx/.docx/zip) engine
│   └── doe_bridge/     # Pure-Rust local HTTP/JSON-RPC server + static UI host (for dev/Linux/web testing)
├── src-tauri/          # Standalone Tauri v2 native Windows desktop shell (WebView2 + Native Save As + NSIS/MSI)
├── ui/                 # Zero-bundler ES2022 frontend (Real-Optical Liquid Glass + 2D SVG + WebGL2 3D Surface)
├── scripts/
│   ├── build-windows.ps1   # One-command Windows .exe / .msi installer builder
│   └── verify_e2e.py       # Headless Chromium Playwright E2E + visual verification suite
└── .github/workflows/
    └── build-windows.yml   # GitHub Actions automatic Windows x64 (.exe + .msi + portable) build
```

---

## Quick Start / วิธีรันและทดสอบ

### 1. Run Verification Tests (Linux / macOS / Windows — 100% Offline)
```bash
RUSTFLAGS="-D warnings" cargo test --workspace
```

### 2. Run Locally via Pure-Rust Bridge (Linux / macOS / Windows)
```bash
cargo build --release -p doe_bridge
./target/release/doe_bridge --host 127.0.0.1 --port 18420 --ui-dir ./ui
# Open http://127.0.0.1:18420
```

### 3. Build Native Windows `.exe` & `.msi` Installers (Tauri v2)
See [`WINDOWS_BUILD_GUIDE.md`](WINDOWS_BUILD_GUIDE.md) for complete bilingual instructions:
- **On Windows 10/11 (PowerShell):**
  ```powershell
  .\scripts\build-windows.ps1
  ```
- **On GitHub Actions (No Windows PC Required):**
  Push to GitHub → **Actions** → **Build Windows Desktop (Tauri v2)** → Download `luminadoe-windows-x64-installers` (`.exe` NSIS setup, `.msi` WiX installer, portable `luminadoe.exe`, and `SHA256SUMS.txt`).

---

## License

MIT License — see [`LICENSE`](LICENSE).

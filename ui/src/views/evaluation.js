/**
 * LuminaDOE — Pre-Experiment Design Evaluation Studio
 * Pure ES2022 module (Zero external dependencies).
 *
 * Exports:
 *   renderEvaluation(container, ctx) -> cleanupFn
 *
 * Matches exact JSON schemas in `crates/doe_bridge/src/serialize.rs`:
 *   - `generate_terms`  -> { terms, labels }
 *   - `evaluate_design` -> DesignEvaluationReport {
 *       df_summary, aliases, term_evaluations, correlation_map, fds, se_grid,
 *       alpha, signal_to_noise, condition_number, d_efficiency_log_det,
 *       average_leverage, max_leverage
 *     }
 */

import { api, copyTableHtml, createLatestRunner, isAbortError } from '../api.js';
import { t, getLang, formatNum, formatPct } from '../i18n.js';
import {
  renderColorMap,
  renderFdsPlot,
  renderContourPlot,
  attachChartToolbar,
} from '../charts/svg2d.js';
import { createSurface3D } from '../charts/webgl3d.js';

// Per-design persisted UI preferences so navigating back preserves settings
const evalPrefsByDesign = new WeakMap();

const ORDER_OPTIONS = ['Linear', '2FI', 'Quadratic', 'Cubic'];
const FDS_SAMPLE_OPTIONS = [1000, 2000, 5000];
const COLORMAP_OPTIONS = [
  { value: 'design-expert', labelKey: 'graphs.colormap.designExpert' },
  { value: 'viridis', labelKey: 'graphs.colormap.viridis' },
  { value: 'plasma', labelKey: 'graphs.colormap.plasma' },
  { value: 'thermal', labelKey: 'graphs.colormap.thermal' },
];

// ---------------------------------------------------------------------------
// Utility Helpers
// ---------------------------------------------------------------------------

function esc(str) {
  return String(str ?? '')
    .replace(/&/g, '&amp;')
    .replace(/</g, '&lt;')
    .replace(/>/g, '&gt;')
    .replace(/"/g, '&quot;');
}

function isFiniteNum(v) {
  return typeof v === 'number' && Number.isFinite(v);
}

function isNumericFactor(f) {
  if (!f) return false;
  if (f.type) return String(f.type).toLowerCase() === 'numeric';
  if (f.kind && typeof f.kind === 'object') return 'Numeric' in f.kind;
  return isFiniteNum(f.low) && isFiniteNum(f.high);
}

function getNumericFactorIndices(design) {
  const out = [];
  const factors = design?.factors || [];
  for (let i = 0; i < factors.length; i++) {
    if (isNumericFactor(factors[i])) out.push(i);
  }
  return out;
}

function formatFactorLabel(f) {
  if (!f) return '';
  const base = f.id && f.name && f.id !== f.name ? `${f.id}: ${f.name}` : f.name || f.id || '';
  return f.units ? `${base} (${f.units})` : base;
}

function sanitizeStem(name) {
  return String(name || 'luminadoe_design')
    .toLowerCase()
    .replace(/[^a-z0-9]+/g, '_')
    .replace(/^_+|_+$/g, '') || 'luminadoe_design';
}

function defaultEvalOrderForDesign(design) {
  const kind = design?.kind || '';
  const numNumeric = getNumericFactorIndices(design).length;
  const activeRuns = (design?.rows || []).filter((r) => !r.ignored).length;

  if (kind === 'CentralComposite' || kind === 'BoxBehnken') return 'Quadratic';
  if (kind === 'PlackettBurman') return 'Linear';
  if (kind === 'TwoLevelFactorial' || kind === 'FractionalFactorial' || kind === 'GeneralFactorial') {
    return (design?.factors?.length || 0) >= 2 ? '2FI' : 'Linear';
  }
  if (numNumeric >= 2 && activeRuns >= 6) return 'Quadratic';
  return (design?.factors?.length || 0) >= 2 ? '2FI' : 'Linear';
}

function defaultHeldValues(design) {
  return (design?.factors || []).map((f) => {
    if (isNumericFactor(f)) {
      const lo = Number(f.low ?? -1);
      const hi = Number(f.high ?? 1);
      return 0.5 * (lo + hi);
    }
    const lvls = f.levels || f.kind?.Categoric?.levels || [];
    return lvls[0] ?? '';
  });
}

function getHeldValues(ctx, design) {
  const hv = ctx?.state?.heldValues;
  if (Array.isArray(hv) && hv.length === (design?.factors?.length || 0)) {
    return hv;
  }
  return defaultHeldValues(design);
}

function getTheme(ctx) {
  return (
    ctx?.state?.theme ||
    (typeof document !== 'undefined' && document.documentElement?.dataset?.theme) ||
    'light'
  );
}

function getOrInitPrefs(design) {
  let prefs = evalPrefsByDesign.get(design);
  const numIdx = getNumericFactorIndices(design);
  if (!prefs) {
    const distinctBlocks = new Set((design?.rows || []).filter((r) => !r.ignored).map((r) => r.block ?? 1));
    prefs = {
      order: defaultEvalOrderForDesign(design),
      includeBlocks: distinctBlocks.size > 1,
      alpha: 0.05,
      signalToNoise: 2.0,
      fdsSamples: 2000,
      factorXIdx: numIdx.length >= 2 ? numIdx[0] : null,
      factorYIdx: numIdx.length >= 2 ? numIdx[1] : null,
      activeSubTab: 'results', // 'results' | 'colormap' | 'fds' | 'se_graphs'
      seLayout: 'both', // 'both' | 'contour' | 'surface'
      colormap: 'design-expert',
      showFloorContours: true,
      showWireframe: true,
    };
    evalPrefsByDesign.set(design, prefs);
  } else {
    // Keep factor indices valid if factors changed
    if (numIdx.length >= 2) {
      if (!numIdx.includes(prefs.factorXIdx)) prefs.factorXIdx = numIdx[0];
      if (!numIdx.includes(prefs.factorYIdx) || prefs.factorYIdx === prefs.factorXIdx) {
        prefs.factorYIdx = numIdx.find((i) => i !== prefs.factorXIdx) ?? numIdx[1];
      }
    } else {
      prefs.factorXIdx = null;
      prefs.factorYIdx = null;
    }
  }
  return prefs;
}

function biText(en, th) {
  return getLang() === 'th' ? th : en;
}

function powerBadgeClass(power) {
  if (!isFiniteNum(power)) return 'badge-neutral';
  if (power >= 0.8) return 'badge-good';
  if (power >= 0.5) return 'badge-warn';
  return 'badge-critical';
}

function vifBadgeInfo(vif) {
  if (!isFiniteNum(vif)) return { cls: 'badge-neutral', text: '—', warn: false };
  const txt = formatNum(vif, 2);
  if (vif > 10) return { cls: 'badge-critical', text: `${txt} ⚠`, warn: true };
  if (vif > 5) return { cls: 'badge-warn', text: txt, warn: true };
  return { cls: 'badge-good', text: txt, warn: false };
}

function buildSeSurfacePayload(seGrid, design, prefs) {
  if (!seGrid || !Array.isArray(seGrid.se_grid)) return null;
  const fx = design.factors[seGrid.factor_x_idx];
  const fy = design.factors[seGrid.factor_y_idx];
  const xLabel = formatFactorLabel(fx) || 'Factor X';
  const yLabel = formatFactorLabel(fy) || 'Factor Y';
  const zLabel = biText('Relative Std Error (SE)', 'ความคลาดเคลื่อนมาตรฐานสัมพัทธ์ (SE)');
  return {
    x_values: seGrid.x_values,
    y_values: seGrid.y_values,
    z_grid: seGrid.se_grid,
    se_grid: seGrid.se_grid,
    factor_x_id: fx?.id || 'X',
    factor_x_name: fx?.name || 'Factor X',
    factor_x_units: fx?.units || '',
    factor_y_id: fy?.id || 'Y',
    factor_y_name: fy?.name || 'Factor Y',
    factor_y_units: fy?.units || '',
    xLabel,
    yLabel,
    zLabel,
    designPoints: [],
    colormap: prefs.colormap,
  };
}

// ---------------------------------------------------------------------------
// Main View Export: renderEvaluation(container, ctx)
// ---------------------------------------------------------------------------

export function renderEvaluation(container, ctx) {
  if (!container) return () => {};
  container.innerHTML = '';

  const design = ctx?.state?.design;
  if (!design || !Array.isArray(design.factors) || design.factors.length === 0) {
    const empty = document.createElement('div');
    empty.className = 'stage-content';
    empty.innerHTML = `
      <div class="glass-panel">
        <div class="empty-state">
          <h3 class="empty-state-title">${esc(t('app.noDesign'))}</h3>
          <p>${esc(biText(
            'Create or load an experimental design first to evaluate statistical power, VIF, alias structure, and FDS.',
            'กรุณาสร้างหรือโหลดแผนการทดลองก่อน เพื่อประเมินอำนาจการทดสอบ (Power), VIF, โครงสร้าง Alias และกราฟ FDS'
          ))}</p>
          <button type="button" class="glass-btn-primary" data-go-wizard>
            ${esc(t('ribbon.newDesign'))}
          </button>
        </div>
      </div>
    `;
    empty.querySelector('[data-go-wizard]')?.addEventListener('click', () => {
      ctx?.navigate?.('wizard');
    });
    container.appendChild(empty);
    return () => {};
  }

  const prefs = getOrInitPrefs(design);
  const numIndices = getNumericFactorIndices(design);
  const distinctBlocks = new Set(
    (design.rows || []).filter((r) => !r.ignored).map((r) => r.block ?? 1)
  );
  const hasMultipleBlocks = distinctBlocks.size > 1;
  const stem = sanitizeStem(design.name);

  let destroyed = false;
  let evalReqSeq = 0;
  let lastReport = null;
  let lastTerms = [];
  let lastTermsOrder = null;
  let lastError = null;
  let surface3d = null;
  let surface3dHostEl = null;
  let surface3dPairKey = null;
  let heldDebounceTimer = null;

  function destroySurface3d() {
    if (surface3d) {
      try {
        surface3d.destroy();
      } catch {
        // ignore cleanup errors
      }
      surface3d = null;
    }
    surface3dHostEl = null;
    surface3dPairKey = null;
  }

  // Root layout wrapper
  const root = document.createElement('div');
  root.className = 'stage-content';

  // Header
  const headerEl = document.createElement('div');
  headerEl.className = 'view-header';
  headerEl.innerHTML = `
    <div>
      <h2 class="view-title">${esc(t('eval.title'))}</h2>
      <p class="view-subtitle">${esc(t('eval.subtitle'))}</p>
    </div>
    <div class="view-actions">
      <span class="glass-pill" data-eval-meta-pill>
        ${esc(design.name || 'Design')} · ${esc(t('app.runsCount', { count: (design.rows || []).length }))}
      </span>
      <button type="button" class="glass-btn-primary" data-action="run-eval">
        ${esc(t('eval.runEval'))}
      </button>
    </div>
  `;
  root.appendChild(headerEl);

  // Control Bar (Liquid Glass)
  const controlBar = document.createElement('div');
  controlBar.className = 'glass-panel p-4';
  controlBar.innerHTML = `
    <div class="form-grid" style="align-items: end;">
      <div class="form-field">
        <label class="form-label" for="eval-order">${esc(t('eval.modelOrder'))}</label>
        <select id="eval-order" class="glass-select sm" data-ctrl="order">
          ${ORDER_OPTIONS.map(
            (ord) =>
              `<option value="${ord}"${prefs.order === ord ? ' selected' : ''}>${esc(
                t(`model.order.${ord}`)
              )}</option>`
          ).join('')}
        </select>
      </div>

      <div class="form-field">
        <label class="form-label" for="eval-alpha">${esc(t('eval.alpha'))}</label>
        <input id="eval-alpha" type="number" class="glass-input sm num" data-ctrl="alpha"
          min="0.001" max="0.5" step="0.01" value="${prefs.alpha}" />
      </div>

      <div class="form-field" style="min-width: 190px;">
        <div class="flex items-center justify-between">
          <label class="form-label" for="eval-snr-num">${esc(t('eval.signalToNoise'))}</label>
          <span class="mono text-xs" style="color: var(--accent-primary); font-weight: 700;" data-snr-readout>${formatNum(
            prefs.signalToNoise,
            1
          )}</span>
        </div>
        <div class="flex items-center gap-2">
          <input type="range" class="glass-range" data-ctrl="snr-range"
            min="0.5" max="5.0" step="0.1" value="${prefs.signalToNoise}" />
          <input id="eval-snr-num" type="number" class="glass-input sm num" data-ctrl="snr-num"
            style="width: 68px; flex-shrink: 0;" min="0.1" max="20" step="0.1" value="${prefs.signalToNoise}" />
        </div>
      </div>

      <div class="form-field">
        <label class="form-label" for="eval-fds-samples">${esc(biText('FDS Samples', 'จำนวนสุ่ม FDS'))}</label>
        <select id="eval-fds-samples" class="glass-select sm" data-ctrl="fds-samples">
          ${FDS_SAMPLE_OPTIONS.map(
            (n) => `<option value="${n}"${prefs.fdsSamples === n ? ' selected' : ''}>${n.toLocaleString()}</option>`
          ).join('')}
        </select>
      </div>

      ${
        numIndices.length >= 2
          ? `
        <div class="form-field">
          <label class="form-label" for="eval-fx">${esc(biText('SE Surface X', 'แกน X (SE)'))}</label>
          <select id="eval-fx" class="glass-select sm" data-ctrl="factor-x">
            ${numIndices
              .map((fi) => {
                const f = design.factors[fi];
                return `<option value="${fi}"${prefs.factorXIdx === fi ? ' selected' : ''}>${esc(
                  `${f.id}: ${f.name}`
                )}</option>`;
              })
              .join('')}
          </select>
        </div>
        <div class="form-field">
          <label class="form-label" for="eval-fy">${esc(biText('SE Surface Y', 'แกน Y (SE)'))}</label>
          <select id="eval-fy" class="glass-select sm" data-ctrl="factor-y">
            ${numIndices
              .map((fi) => {
                const f = design.factors[fi];
                return `<option value="${fi}"${prefs.factorYIdx === fi ? ' selected' : ''}>${esc(
                  `${f.id}: ${f.name}`
                )}</option>`;
              })
              .join('')}
          </select>
        </div>
      `
          : ''
      }

      <div class="form-field" style="justify-content: center;">
        <label class="flex items-center gap-2" style="cursor: pointer; min-height: 28px; font-size: var(--text-xs); font-weight: 600; color: var(--text-secondary);">
          <input type="checkbox" data-ctrl="include-blocks" ${prefs.includeBlocks ? 'checked' : ''} />
          <span>${esc(t('eval.includeBlocks'))}${
            hasMultipleBlocks ? ` (${distinctBlocks.size})` : ''
          }</span>
        </label>
      </div>
    </div>
  `;
  root.appendChild(controlBar);

  // Sub-tabs Navigation Bar
  const subTabsWrap = document.createElement('div');
  subTabsWrap.className = 'flex items-center justify-between flex-wrap gap-2';
  subTabsWrap.innerHTML = `
    <div class="glass-tabs" role="tablist" data-eval-tabs>
      <button type="button" class="glass-tab${prefs.activeSubTab === 'results' ? ' active' : ''}" data-subtab="results">
        <span class="step-num">1</span>
        <span>${esc(biText('Results & Power', 'ผลประเมินและ Power'))}</span>
      </button>
      <button type="button" class="glass-tab${prefs.activeSubTab === 'colormap' ? ' active' : ''}" data-subtab="colormap">
        <span class="step-num">2</span>
        <span>${esc(t('eval.colorMapTab'))}</span>
      </button>
      <button type="button" class="glass-tab${prefs.activeSubTab === 'fds' ? ' active' : ''}" data-subtab="fds">
        <span class="step-num">3</span>
        <span>${esc(t('eval.fdsTab'))}</span>
      </button>
      <button type="button" class="glass-tab${prefs.activeSubTab === 'se_graphs' ? ' active' : ''}" data-subtab="se_graphs">
        <span class="step-num">4</span>
        <span>${esc(biText('Standard Error (2D / 3D)', 'กราฟ Std Error (2D / 3D)'))}</span>
      </button>
    </div>
    <div class="flex items-center gap-2" data-eval-status></div>
  `;
  root.appendChild(subTabsWrap);

  // Dynamic Body Container
  const bodyEl = document.createElement('div');
  bodyEl.className = 'flex-col gap-4';
  root.appendChild(bodyEl);

  container.appendChild(root);

  const statusSlot = subTabsWrap.querySelector('[data-eval-status]');

  function setStatus(html) {
    if (statusSlot) statusSlot.innerHTML = html;
  }

  function updateTabButtons() {
    subTabsWrap.querySelectorAll('[data-subtab]').forEach((btn) => {
      btn.classList.toggle('active', btn.dataset.subtab === prefs.activeSubTab);
    });
  }

  // -------------------------------------------------------------------------
  // Render Sub-Tab Content
  // -------------------------------------------------------------------------

  function renderSubTab(inPlaceSeUpdate = false) {
    if (destroyed) return;

    // Fast path: live held-values update on SE 2D/3D tab without losing WebGL2 camera!
    if (
      inPlaceSeUpdate &&
      prefs.activeSubTab === 'se_graphs' &&
      lastReport?.se_grid &&
      ((surface3dHostEl && bodyEl.contains(surface3dHostEl)) ||
        (seContourHostEl && bodyEl.contains(seContourHostEl)))
    ) {
      updateSeGraphsInPlace();
      return;
    }

    // Tear down WebGL2 cleanly whenever leaving SE graphs or rebuilding DOM
    destroySurface3d();
    bodyEl.innerHTML = '';

    if (prefs.activeSubTab === 'se_graphs' && numIndices.length >= 2 && prefs.factorXIdx !== null && prefs.factorYIdx !== null) {
      ctx?.setAxisRoles?.({ x: prefs.factorXIdx, y: prefs.factorYIdx });
    } else {
      ctx?.setAxisRoles?.({});
    }

    if (lastError) {
      bodyEl.innerHTML = `
        <div class="alert-critical">
          <span class="alert-icon">⚠</span>
          <div class="alert-content">
            <div class="alert-title">${esc(biText('Design Evaluation Failed', 'ไม่สามารถประเมินแผนการทดลองได้'))}</div>
            <div class="alert-body">${esc(lastError)}</div>
          </div>
        </div>
      `;
      return;
    }

    if (!lastReport) {
      bodyEl.innerHTML = `
        <div class="glass-panel">
          <div class="empty-state">
            <span class="loading-spinner"></span>
            <p>${esc(t('common.loading'))}</p>
          </div>
        </div>
      `;
      return;
    }

    if (prefs.activeSubTab === 'results') {
      renderResultsAndPower(lastReport);
    } else if (prefs.activeSubTab === 'colormap') {
      renderCorrelationMapTab(lastReport);
    } else if (prefs.activeSubTab === 'fds') {
      renderFdsTab(lastReport);
    } else if (prefs.activeSubTab === 'se_graphs') {
      renderSeGraphsTab(lastReport);
    }
  }

  function renderResultsAndPower(rep) {
    const df = rep.df_summary || {};
    const terms = rep.term_evaluations || [];
    const aliases = rep.aliases || [];

    // 1. Degrees of Freedom KPI Cards
    const peClass =
      (df.pure_error_df ?? 0) >= 3
        ? 'kpi-good'
        : (df.pure_error_df ?? 0) >= 1
          ? 'kpi-warn'
          : 'kpi-bad';
    const lofClass = (df.lack_of_fit_df ?? 0) >= 3 ? 'kpi-good' : (df.lack_of_fit_df ?? 0) >= 1 ? 'kpi-warn' : '';
    const condClass =
      isFiniteNum(rep.condition_number) && rep.condition_number > 100
        ? 'kpi-bad'
        : isFiniteNum(rep.condition_number) && rep.condition_number > 10
          ? 'kpi-warn'
          : 'kpi-good';

    const kpiSection = document.createElement('div');
    kpiSection.className = 'flex-col gap-3';
    kpiSection.innerHTML = `
      <div class="kpi-grid">
        <div class="glass-card kpi-card kpi-primary">
          <div class="kpi-label">${esc(biText('Total Runs', 'จำนวนการทดลองทั้งหมด'))}</div>
          <div class="kpi-value">${esc(df.total_runs ?? '—')}</div>
          <div class="kpi-sub">${esc(t('eval.totalDf'))}: ${esc(df.total_df ?? '—')}</div>
        </div>
        <div class="glass-card kpi-card">
          <div class="kpi-label">${esc(t('eval.modelDf'))}</div>
          <div class="kpi-value">${esc(df.model_df ?? '—')}</div>
          <div class="kpi-sub">${esc(biText('Aliased Terms', 'เทอมที่ปะปน'))}: ${esc(df.aliased_terms_count ?? 0)}</div>
        </div>
        <div class="glass-card kpi-card">
          <div class="kpi-label">${esc(biText('Block df', 'Block df'))}</div>
          <div class="kpi-value">${esc(df.block_df ?? 0)}</div>
          <div class="kpi-sub">${esc(prefs.includeBlocks ? biText('Blocks Included', 'รวมบล็อกแล้ว') : biText('Blocks Excluded', 'ไม่รวมบล็อก'))}</div>
        </div>
        <div class="glass-card kpi-card">
          <div class="kpi-label">${esc(biText('Residual df', 'Residual df'))}</div>
          <div class="kpi-value">${esc(df.residual_df ?? '—')}</div>
          <div class="kpi-sub">${esc(biText('Replicate Groups', 'กลุ่มซ้ำ'))}: ${esc(df.replicate_groups ?? 0)}</div>
        </div>
        <div class="glass-card kpi-card ${lofClass}">
          <div class="kpi-label">${esc(t('eval.lofDf'))}</div>
          <div class="kpi-value">${esc(df.lack_of_fit_df ?? '—')}</div>
          <div class="kpi-sub">${esc(biText('Recommend ≥ 3', 'แนะนำ ≥ 3'))}</div>
        </div>
        <div class="glass-card kpi-card ${peClass}">
          <div class="kpi-label">${esc(t('eval.pureErrorDf'))}</div>
          <div class="kpi-value">${esc(df.pure_error_df ?? '—')}</div>
          <div class="kpi-sub">${esc(biText('Recommend ≥ 3–4', 'แนะนำ ≥ 3–4'))}</div>
        </div>
      </div>

      <div class="kpi-grid">
        <div class="glass-card kpi-card ${condClass}">
          <div class="kpi-label">${esc(t('eval.conditionNumber'))}</div>
          <div class="kpi-value">${esc(formatNum(rep.condition_number, 2))}</div>
          <div class="kpi-sub">${esc(biText('Ideal ≈ 1.0 (Orthogonal)', 'ค่าอุดมคติ ≈ 1.0'))}</div>
        </div>
        <div class="glass-card kpi-card">
          <div class="kpi-label">${esc(biText('Average Leverage', 'ค่า Leverage เฉลี่ย'))}</div>
          <div class="kpi-value">${esc(formatNum(rep.average_leverage, 4))}</div>
          <div class="kpi-sub">${esc(biText('p / n', 'p / n'))}</div>
        </div>
        <div class="glass-card kpi-card ${
          isFiniteNum(rep.max_leverage) && rep.max_leverage > 0.99 ? 'kpi-bad' : ''
        }">
          <div class="kpi-label">${esc(biText('Max Leverage', 'ค่า Leverage สูงสุด'))}</div>
          <div class="kpi-value">${esc(formatNum(rep.max_leverage, 4))}</div>
          <div class="kpi-sub">${esc(biText('Avoid leverage = 1.0', 'ควรหลีกเลี่ยงค่า 1.0'))}</div>
        </div>
        <div class="glass-card kpi-card">
          <div class="kpi-label">${esc(biText("D-Efficiency log|X'X|", "D-Efficiency log|X'X|"))}</div>
          <div class="kpi-value">${esc(formatNum(rep.d_efficiency_log_det, 3))}</div>
          <div class="kpi-sub">α = ${esc(rep.alpha)} · Δ/σ = ${esc(formatNum(rep.signal_to_noise, 2))}</div>
        </div>
      </div>
    `;
    bodyEl.appendChild(kpiSection);

    // 2. Term Evaluation Table
    const termSurface = document.createElement('div');
    termSurface.className = 'scientific-surface';
    termSurface.innerHTML = `
      <div class="scientific-surface-header">
        <h3 class="scientific-surface-title">
          <span>${esc(t('eval.powerTable'))}</span>
          <span class="glass-badge badge-primary">${esc(prefs.order)} · ${terms.length} ${esc(biText('terms', 'เทอม'))}</span>
        </h3>
        <div class="flex items-center gap-2">
          <span class="text-xs text-muted">α = ${esc(rep.alpha)}, Δ/σ = ${esc(formatNum(rep.signal_to_noise, 1))}</span>
          <button type="button" class="glass-btn glass-btn-sm" data-copy-table>
            ${esc(t('anova.copyTable'))}
          </button>
        </div>
      </div>
      <div class="stat-table-wrap">
        <table class="stat-table" data-eval-term-table>
          <thead>
            <tr>
              <th>${esc(t('eval.term'))}</th>
              <th class="num">${esc(t('eval.stdErr'))} (SE β)</th>
              <th class="num" title="${esc(t('tooltip.vif'))}">${esc(t('eval.vif'))}</th>
              <th class="num">${esc(t('eval.riSquared'))} (R²<sub>i</sub>)</th>
              <th class="num">${esc(t('eval.power'))}</th>
              <th>${esc(biText('Status', 'สถานะ'))}</th>
            </tr>
          </thead>
          <tbody>
            ${
              terms.length === 0
                ? `<tr><td colspan="6" class="text-center text-muted">${esc(t('common.noData'))}</td></tr>`
                : terms
                    .map((row) => {
                      const vifInfo = vifBadgeInfo(row.vif);
                      const pwrCls = powerBadgeClass(row.power);
                      const pwrTxt = isFiniteNum(row.power) ? formatPct(row.power, 1, true) : '—';
                      const rowCls = row.is_aliased
                        ? 'row-aliased'
                        : isFiniteNum(row.vif) && row.vif > 10
                          ? 'row-lof-sig'
                          : '';
                      return `
                        <tr class="${rowCls}">
                          <td class="mono" style="font-weight: 600;">${esc(row.label)}</td>
                          <td class="num">${esc(formatNum(row.std_error_beta, 4))}</td>
                          <td class="num">
                            ${
                              isFiniteNum(row.vif)
                                ? `<span class="glass-badge ${vifInfo.cls}">${esc(vifInfo.text)}</span>`
                                : '—'
                            }
                          </td>
                          <td class="num">${esc(formatNum(row.r_squared_i, 4))}</td>
                          <td class="num">
                            <span class="glass-badge ${pwrCls}">${esc(pwrTxt)}</span>
                          </td>
                          <td>
                            ${
                              row.is_aliased
                                ? `<span class="glass-badge badge-critical">${esc(t('fit.aliased'))}</span>`
                                : `<span class="glass-badge badge-good">${esc(biText('Estimable', 'ประมาณค่าได้'))}</span>`
                            }
                          </td>
                        </tr>
                      `;
                    })
                    .join('')
            }
          </tbody>
        </table>
      </div>
    `;
    termSurface.querySelector('[data-copy-table]')?.addEventListener('click', async () => {
      try {
        await copyTableHtml(termSurface.querySelector('[data-eval-term-table]'));
        ctx?.toast?.(t('anova.copied'), 'good');
      } catch (err) {
        ctx?.toast?.(String(err.message || err), 'error');
      }
    });
    bodyEl.appendChild(termSurface);

    // 3. Alias / Confounding Structure Table
    const aliasSurface = document.createElement('div');
    aliasSurface.className = 'scientific-surface';
    aliasSurface.innerHTML = `
      <div class="scientific-surface-header">
        <h3 class="scientific-surface-title">
          <span>${esc(t('eval.aliasesTitle'))}</span>
          ${
            aliases.length === 0
              ? `<span class="glass-badge badge-good">${esc(biText('Clear · No Aliasing', 'ชัดเจน · ไม่มีการปะปน'))}</span>`
              : `<span class="glass-badge badge-warn">${aliases.length} ${esc(biText('confounded', 'คู่ที่ปะปน'))}</span>`
          }
        </h3>
        ${
          aliases.length > 0
            ? `<button type="button" class="glass-btn glass-btn-sm" data-copy-alias>${esc(
                t('anova.copyTable')
              )}</button>`
            : ''
        }
      </div>
      <div class="scientific-surface-body">
        ${
          aliases.length === 0
            ? `
              <div class="alert-good">
                <span class="alert-icon">✓</span>
                <div class="alert-content">
                  <div class="alert-title">${esc(t('eval.noAliases'))}</div>
                  <div class="alert-body">${esc(biText(
                    'All evaluated model columns are linearly independent with no confounding relations.',
                    'ทุกคอลัมน์ในแบบจำลองที่ประเมินมีความเป็นอิสระเชิงเส้นต่อกัน ไม่มีปัญหาการปะปนของอิทธิพล'
                  ))}</div>
                </div>
              </div>
            `
            : `
              <div class="stat-table-wrap">
                <table class="stat-table" data-alias-table>
                  <thead>
                    <tr>
                      <th>${esc(t('eval.term'))}</th>
                      <th>${esc(biText('Scope', 'สถานะในแบบจำลอง'))}</th>
                      <th>${esc(biText('Alias Relation', 'สมการการปะปน (Alias Expression)'))}</th>
                      <th>${esc(biText('Confounded With', 'ปะปนกับเทอม'))}</th>
                    </tr>
                  </thead>
                  <tbody>
                    ${aliases
                      .map((a) => {
                        const pairs = Array.isArray(a.aliased_with)
                          ? a.aliased_with
                              .map(([lbl, c]) => {
                                const sign = Number(c) >= 0 ? '+' : '';
                                return `${sign}${formatNum(c, 2)}·${lbl}`;
                              })
                              .join(', ')
                          : '—';
                        return `
                          <tr class="${a.is_in_model ? 'row-aliased' : ''}">
                            <td class="mono" style="font-weight: 700;">${esc(a.term_label)}</td>
                            <td>
                              <span class="glass-badge ${a.is_in_model ? 'badge-critical' : 'badge-warn'}">
                                ${esc(
                                  a.is_in_model
                                    ? biText('In Model', 'อยู่ในแบบจำลอง')
                                    : biText('Higher Order', 'ลำดับสูงกว่า')
                                )}
                              </span>
                            </td>
                            <td class="mono" style="font-weight: 600;">${esc(a.expression)}</td>
                            <td class="mono text-xs text-muted">${esc(pairs)}</td>
                          </tr>
                        `;
                      })
                      .join('')}
                  </tbody>
                </table>
              </div>
            `
        }
      </div>
    `;
    aliasSurface.querySelector('[data-copy-alias]')?.addEventListener('click', async () => {
      try {
        await copyTableHtml(aliasSurface.querySelector('[data-alias-table]'));
        ctx?.toast?.(t('anova.copied'), 'good');
      } catch (err) {
        ctx?.toast?.(String(err.message || err), 'error');
      }
    });
    bodyEl.appendChild(aliasSurface);
  }

  function renderCorrelationMapTab(rep) {
    const frame = document.createElement('div');
    frame.className = 'chart-frame';
    frame.innerHTML = `
      <div class="chart-header">
        <div class="chart-title-group">
          <h3 class="chart-title">${esc(t('eval.colorMapTitle'))}</h3>
          <span class="chart-subtitle">${esc(biText(
            'Dark blue (|r| = 0) indicates ideal orthogonality; crimson (|r| = 1) indicates full aliasing.',
            'สีน้ำเงินเข้ม (|r| = 0) แสดงความตั้งฉากสมบูรณ์; สีแดงเข้ม (|r| = 1) แสดงการปะปนกันสมบูรณ์ (Aliased)'
          ))}</span>
        </div>
        <span class="glass-badge badge-primary">${esc(prefs.order)}</span>
      </div>
      <div class="chart-svg-host" style="flex-direction: column;" data-cmap-host></div>
    `;
    bodyEl.appendChild(frame);

    const host = frame.querySelector('[data-cmap-host]');
    const svg = renderColorMap(host, rep.correlation_map, {
      theme: getTheme(ctx),
      title: t('eval.colorMapTitle'),
    });
    if (svg) {
      attachChartToolbar(host, svg, `${stem}_correlation_map`);
    }
  }

  function renderFdsTab(rep) {
    const fds = rep.fds || {};
    const kpiRow = document.createElement('div');
    kpiRow.className = 'kpi-grid';
    kpiRow.innerHTML = `
      <div class="glass-card kpi-card kpi-good">
        <div class="kpi-label">${esc(biText('Min SE', 'Min SE'))}</div>
        <div class="kpi-value">${esc(formatNum(fds.min_se, 4))}</div>
        <div class="kpi-sub">${esc(biText('Best precision point', 'ความแม่นยำสูงสุด'))}</div>
      </div>
      <div class="glass-card kpi-card">
        <div class="kpi-label">${esc(t('eval.fdsMedian'))}</div>
        <div class="kpi-value">${esc(formatNum(fds.median_se, 4))}</div>
        <div class="kpi-sub">${esc(biText('At FDS = 0.50', 'ที่สัดส่วน 50%'))}</div>
      </div>
      <div class="glass-card kpi-card kpi-primary" title="${esc(t('tooltip.fds'))}">
        <div class="kpi-label">${esc(t('eval.fdsAt80'))}</div>
        <div class="kpi-value">${esc(formatNum(fds.se_at_80pct, 4))}</div>
        <div class="kpi-sub">${esc(biText('80% of design volume', 'ครอบคลุม 80% ของพื้นที่'))}</div>
      </div>
      <div class="glass-card kpi-card">
        <div class="kpi-label">${esc(t('eval.fdsMean'))}</div>
        <div class="kpi-value">${esc(formatNum(fds.mean_se, 4))}</div>
        <div class="kpi-sub">${esc(biText('Average relative SE', 'ค่าเฉลี่ย SE สัมพัทธ์'))}</div>
      </div>
      <div class="glass-card kpi-card ${isFiniteNum(fds.max_se) && fds.max_se > 1.5 ? 'kpi-warn' : ''}">
        <div class="kpi-label">${esc(biText('Max SE', 'Max SE'))}</div>
        <div class="kpi-value">${esc(formatNum(fds.max_se, 4))}</div>
        <div class="kpi-sub">${esc(biText('Corner / boundary peak', 'ขอบเขตสูงสุด'))}</div>
      </div>
    `;
    bodyEl.appendChild(kpiRow);

    const frame = document.createElement('div');
    frame.className = 'chart-frame';
    frame.innerHTML = `
      <div class="chart-header">
        <div class="chart-title-group">
          <h3 class="chart-title">${esc(t('eval.fdsTitle'))}</h3>
          <span class="chart-subtitle">${esc(t('tooltip.fds'))}</span>
        </div>
        <span class="glass-badge badge-info">${prefs.fdsSamples.toLocaleString()} ${esc(biText('Halton samples', 'จุดสุ่ม Halton'))}</span>
      </div>
      <div class="chart-svg-host" style="flex-direction: column;" data-fds-host></div>
    `;
    bodyEl.appendChild(frame);

    const host = frame.querySelector('[data-fds-host]');
    const svg = renderFdsPlot(host, fds, {
      theme: getTheme(ctx),
      title: t('eval.fdsTitle'),
    });
    if (svg) {
      attachChartToolbar(host, svg, `${stem}_fds_graph`);
    }
  }

  let seContourHostEl = null;

  function renderSeContourIntoHost(rep) {
    if (!seContourHostEl || !rep?.se_grid) return;
    const payload = buildSeSurfacePayload(rep.se_grid, design, prefs);
    if (!payload) return;
    const svg = renderContourPlot(seContourHostEl, payload, {
      colormap: prefs.colormap,
      theme: getTheme(ctx),
      title: t('eval.seContour'),
      subtitle: `${payload.xLabel} vs ${payload.yLabel} · SE ∈ [${formatNum(rep.se_grid.se_min, 3)}, ${formatNum(rep.se_grid.se_max, 3)}]`,
    });
    if (svg) {
      attachChartToolbar(seContourHostEl, svg, `${stem}_se_contour`);
    }
  }

  function renderSeSurface3dIntoHost(rep) {
    if (!surface3dHostEl || !rep?.se_grid) return;
    const payload = buildSeSurfacePayload(rep.se_grid, design, prefs);
    if (!payload) return;
    const pairKey = `${rep.se_grid.factor_x_idx}:${rep.se_grid.factor_y_idx}`;

    if (surface3d && surface3dPairKey === pairKey) {
      // Update in-place WITHOUT losing 3D camera rotation!
      surface3d.update(payload, {
        colormap: prefs.colormap,
        showFloorContours: prefs.showFloorContours,
        showWireframe: prefs.showWireframe,
        showDesignPoints: false,
        theme: getTheme(ctx),
      });
    } else {
      destroySurface3d();
      surface3dHostEl = bodyEl.querySelector('[data-se-surface-host]');
      if (!surface3dHostEl) return;
      surface3d = createSurface3D(surface3dHostEl, payload, {
        colormap: prefs.colormap,
        showFloorContours: prefs.showFloorContours,
        showWireframe: prefs.showWireframe,
        showDesignPoints: false,
        theme: getTheme(ctx),
      });
      surface3dPairKey = pairKey;
    }
  }

  function updateSeGraphsInPlace() {
    if (!lastReport?.se_grid) return;
    const rangeBadge = bodyEl.querySelector('[data-se-range-badge]');
    if (rangeBadge) {
      rangeBadge.textContent = `SE: ${formatNum(lastReport.se_grid.se_min, 3)} – ${formatNum(lastReport.se_grid.se_max, 3)}`;
    }
    if (prefs.seLayout === 'both' || prefs.seLayout === 'contour') {
      renderSeContourIntoHost(lastReport);
    }
    if (prefs.seLayout === 'both' || prefs.seLayout === 'surface') {
      renderSeSurface3dIntoHost(lastReport);
    }
  }

  function renderSeGraphsTab(rep) {
    if (numIndices.length < 2 || !rep.se_grid) {
      bodyEl.innerHTML = `
        <div class="glass-panel">
          <div class="empty-state">
            <h3 class="empty-state-title">${esc(biText('Standard Error Surface Unavailable', 'ไม่สามารถสร้างกราฟ Standard Error 2D/3D'))}</h3>
            <p>${esc(biText(
              'At least 2 numeric factors are required to plot 2D Contour and 3D Standard Error surfaces.',
              'ต้องมีปัจจัยชนิดตัวเลข (Numeric) อย่างน้อย 2 ปัจจัยจึงจะสามารถสร้างกราฟ Contour 2 มิติ และพื้นผิว 3 มิติของ Standard Error ได้'
            ))}</p>
          </div>
        </div>
      `;
      return;
    }

    // Toolbar for SE Graphs (Layout mode + Colormap + 3D options)
    const bar = document.createElement('div');
    bar.className = 'glass-card p-3 flex items-center justify-between flex-wrap gap-3';
    bar.innerHTML = `
      <div class="flex items-center gap-3 flex-wrap">
        <div class="glass-segmented" data-se-layout>
          <button type="button" class="glass-segmented-btn${prefs.seLayout === 'both' ? ' active' : ''}" data-layout="both">
            ${esc(biText('Side-by-Side', 'เทียบคู่ 2D & 3D'))}
          </button>
          <button type="button" class="glass-segmented-btn${prefs.seLayout === 'contour' ? ' active' : ''}" data-layout="contour">
            ${esc(biText('2D Contour', 'คอนทัวร์ 2D'))}
          </button>
          <button type="button" class="glass-segmented-btn${prefs.seLayout === 'surface' ? ' active' : ''}" data-layout="surface">
            ${esc(biText('3D Surface', 'พื้นผิว 3D'))}
          </button>
        </div>

        <div class="flex items-center gap-2">
          <label class="form-label" style="white-space: nowrap;">${esc(t('graphs.colormap'))}</label>
          <select class="glass-select sm" style="width: 140px;" data-se-cmap>
            ${COLORMAP_OPTIONS.map(
              (c) => `<option value="${c.value}"${prefs.colormap === c.value ? ' selected' : ''}>${esc(t(c.labelKey))}</option>`
            ).join('')}
          </select>
        </div>

        <label class="flex items-center gap-1 text-xs" style="cursor: pointer; color: var(--text-secondary);">
          <input type="checkbox" data-se-floor ${prefs.showFloorContours ? 'checked' : ''} />
          <span>${esc(t('graphs.showFloor'))}</span>
        </label>
        <label class="flex items-center gap-1 text-xs" style="cursor: pointer; color: var(--text-secondary);">
          <input type="checkbox" data-se-wire ${prefs.showWireframe ? 'checked' : ''} />
          <span>${esc(t('graphs.showWireframe'))}</span>
        </label>
      </div>

      <div class="flex items-center gap-2">
        <span class="glass-badge badge-primary" data-se-range-badge>
          SE: ${esc(formatNum(rep.se_grid.se_min, 3))} – ${esc(formatNum(rep.se_grid.se_max, 3))}
        </span>
      </div>
    `;
    bodyEl.appendChild(bar);

    const gridWrap = document.createElement('div');
    gridWrap.className = prefs.seLayout === 'both' ? 'chart-grid-2' : 'flex-col gap-4';

    seContourHostEl = null;
    surface3dHostEl = null;

    if (prefs.seLayout === 'both' || prefs.seLayout === 'contour') {
      const contourFrame = document.createElement('div');
      contourFrame.className = 'chart-frame';
      contourFrame.innerHTML = `
        <div class="chart-header">
          <div class="chart-title-group">
            <h3 class="chart-title">${esc(t('eval.seContour'))}</h3>
            <span class="chart-subtitle">${esc(biText(
              'Adjust other factors live in the Factors Tool dock on the right.',
              'ปรับค่าปัจจัยอื่นแบบเรียลไทม์ได้จากแถบ Factors Tool ด้านขวา'
            ))}</span>
          </div>
        </div>
        <div class="chart-svg-host" style="flex-direction: column;" data-se-contour-host></div>
      `;
      gridWrap.appendChild(contourFrame);
      seContourHostEl = contourFrame.querySelector('[data-se-contour-host]');
    }

    if (prefs.seLayout === 'both' || prefs.seLayout === 'surface') {
      const surfaceFrame = document.createElement('div');
      surfaceFrame.className = 'chart-frame';
      surfaceFrame.innerHTML = `
        <div class="chart-header">
          <div class="chart-title-group">
            <h3 class="chart-title">${esc(t('eval.seSurface'))}</h3>
            <span class="chart-subtitle">${esc(biText(
              'Drag to orbit · Scroll to zoom · Camera stays locked during live slicing',
              'ลากเพื่อหมุนมุมมอง · เลื่อนลูกกลิ้งเพื่อซูม · คงมุมกล้องขณะปรับค่าปัจจัย'
            ))}</span>
          </div>
          <div class="chart-toolbar">
            <button type="button" class="glass-btn glass-btn-sm" data-export-dpi="300">${esc(t('export.png300'))}</button>
            <button type="button" class="glass-btn glass-btn-sm" data-export-dpi="600">${esc(t('export.png600'))}</button>
          </div>
        </div>
        <div class="chart-3d-host" style="height: ${prefs.seLayout === 'surface' ? '520px' : '440px'};" data-se-surface-host></div>
      `;
      surfaceFrame.querySelectorAll('[data-export-dpi]').forEach((btn) => {
        btn.addEventListener('click', () => {
          const dpi = Number(btn.dataset.exportDpi) || 300;
          surface3d?.exportPng(`${stem}_se_surface_${dpi}dpi.png`, dpi);
        });
      });
      gridWrap.appendChild(surfaceFrame);
      surface3dHostEl = surfaceFrame.querySelector('[data-se-surface-host]');
    }

    bodyEl.appendChild(gridWrap);

    if (seContourHostEl) renderSeContourIntoHost(rep);
    if (surface3dHostEl) renderSeSurface3dIntoHost(rep);

    // Wire toolbar controls
    bar.querySelectorAll('[data-layout]').forEach((btn) => {
      btn.addEventListener('click', () => {
        prefs.seLayout = btn.dataset.layout;
        renderSubTab(false);
      });
    });

    bar.querySelector('[data-se-cmap]')?.addEventListener('change', (e) => {
      prefs.colormap = e.target.value;
      if (surface3d) surface3d.setColormap(prefs.colormap);
      if (seContourHostEl) renderSeContourIntoHost(lastReport);
    });

    bar.querySelector('[data-se-floor]')?.addEventListener('change', (e) => {
      prefs.showFloorContours = e.target.checked;
      surface3d?.setOptions({ showFloorContours: prefs.showFloorContours });
    });

    bar.querySelector('[data-se-wire]')?.addEventListener('change', (e) => {
      prefs.showWireframe = e.target.checked;
      surface3d?.setOptions({ showWireframe: prefs.showWireframe });
    });
  }

  // -------------------------------------------------------------------------
  // Backend Evaluation Runner (Coalesced + AbortSignal)
  // -------------------------------------------------------------------------

  const evalRunner = createLatestRunner(async ({ inPlaceSeUpdate = false, fastFds = false } = {}, signal) => {
    if (destroyed || signal?.aborted) return;
    const seq = ++evalReqSeq;
    const runBtn = headerEl.querySelector('[data-action="run-eval"]');
    if (runBtn && !inPlaceSeUpdate) runBtn.disabled = true;
    setStatus(`<span class="glass-pill"><span class="loading-spinner"></span> ${esc(t('common.loading'))}</span>`);

    try {
      if (!inPlaceSeUpdate || lastTermsOrder !== prefs.order || lastTerms.length === 0) {
        const termRes = await api.generateTerms(
          {
            factors: design.factors,
            order: prefs.order,
          },
          { signal }
        );
        if (destroyed || signal?.aborted || seq !== evalReqSeq) return;
        lastTerms = termRes?.terms || [];
        lastTermsOrder = prefs.order;
      }

      const seGridFactors =
        numIndices.length >= 2 && prefs.factorXIdx !== null && prefs.factorYIdx !== null && prefs.factorXIdx !== prefs.factorYIdx
          ? [prefs.factorXIdx, prefs.factorYIdx]
          : null;

      const report = await api.evaluateDesign(
        {
          table: design,
          terms: lastTerms,
          include_blocks: prefs.includeBlocks,
          alpha: prefs.alpha,
          signal_to_noise: prefs.signalToNoise,
          fds_samples: fastFds ? Math.min(prefs.fdsSamples, 500) : prefs.fdsSamples,
          se_grid_factors: seGridFactors,
          se_grid_resolution: 29,
          held_values: getHeldValues(ctx, design),
        },
        { signal }
      );

      if (destroyed || signal?.aborted || seq !== evalReqSeq) return;
      lastReport = report;
      lastError = null;
      if (runBtn) runBtn.disabled = false;

      const aliasedCount = report?.df_summary?.aliased_terms_count || 0;
      setStatus(
        aliasedCount > 0
          ? `<span class="glass-badge badge-warn">⚠ ${aliasedCount} ${esc(biText('Aliased', 'เทอมปะปน'))}</span>`
          : `<span class="glass-badge badge-good">✓ ${esc(biText('Full Rank', 'ประเมินครบสมบูรณ์'))}</span>`
      );
      renderSubTab(inPlaceSeUpdate);
    } catch (err) {
      if (isAbortError(err) || signal?.aborted || destroyed || seq !== evalReqSeq) return;
      if (runBtn) runBtn.disabled = false;
      lastError = String(err?.message || err);
      setStatus(`<span class="glass-badge badge-critical">Error</span>`);
      renderSubTab(false);
    }
  });

  function runEvaluation(opts = {}) {
    if (destroyed) return;
    evalRunner(opts);
  }

  // -------------------------------------------------------------------------
  // Event Wiring
  // -------------------------------------------------------------------------

  headerEl.querySelector('[data-action="run-eval"]')?.addEventListener('click', () => {
    runEvaluation();
  });

  controlBar.querySelector('[data-ctrl="order"]')?.addEventListener('change', (e) => {
    prefs.order = e.target.value;
    runEvaluation();
  });

  controlBar.querySelector('[data-ctrl="alpha"]')?.addEventListener('change', (e) => {
    const v = parseFloat(e.target.value);
    if (Number.isFinite(v) && v > 0 && v < 1) {
      prefs.alpha = v;
      runEvaluation();
    } else {
      e.target.value = String(prefs.alpha);
    }
  });

  const snrRange = controlBar.querySelector('[data-ctrl="snr-range"]');
  const snrNum = controlBar.querySelector('[data-ctrl="snr-num"]');
  const snrReadout = controlBar.querySelector('[data-snr-readout]');
  let snrDebounce = null;

  const applySnr = (val, immediate = false) => {
    const clamped = Math.max(0.1, Math.min(20, val));
    prefs.signalToNoise = clamped;
    if (snrRange) snrRange.value = String(Math.min(5, Math.max(0.5, clamped)));
    if (snrNum) snrNum.value = String(clamped);
    if (snrReadout) snrReadout.textContent = formatNum(clamped, 1);
    if (snrDebounce) clearTimeout(snrDebounce);
    if (immediate) {
      runEvaluation();
    } else {
      snrDebounce = setTimeout(() => runEvaluation(), 140);
    }
  };

  snrRange?.addEventListener('input', (e) => {
    const v = parseFloat(e.target.value);
    if (Number.isFinite(v)) applySnr(v, false);
  });
  snrNum?.addEventListener('change', (e) => {
    const v = parseFloat(e.target.value);
    if (Number.isFinite(v)) applySnr(v, true);
    else e.target.value = String(prefs.signalToNoise);
  });

  controlBar.querySelector('[data-ctrl="fds-samples"]')?.addEventListener('change', (e) => {
    const n = parseInt(e.target.value, 10);
    if (Number.isFinite(n) && n >= 100) {
      prefs.fdsSamples = n;
      runEvaluation();
    }
  });

  controlBar.querySelector('[data-ctrl="include-blocks"]')?.addEventListener('change', (e) => {
    prefs.includeBlocks = e.target.checked;
    runEvaluation();
  });

  const fxSel = controlBar.querySelector('[data-ctrl="factor-x"]');
  const fySel = controlBar.querySelector('[data-ctrl="factor-y"]');

  fxSel?.addEventListener('change', (e) => {
    const nextX = parseInt(e.target.value, 10);
    if (nextX === prefs.factorYIdx) {
      prefs.factorYIdx = prefs.factorXIdx;
      if (fySel) fySel.value = String(prefs.factorYIdx);
    }
    prefs.factorXIdx = nextX;
    runEvaluation({ inPlaceSeUpdate: false });
  });

  fySel?.addEventListener('change', (e) => {
    const nextY = parseInt(e.target.value, 10);
    if (nextY === prefs.factorXIdx) {
      prefs.factorXIdx = prefs.factorYIdx;
      if (fxSel) fxSel.value = String(prefs.factorXIdx);
    }
    prefs.factorYIdx = nextY;
    runEvaluation({ inPlaceSeUpdate: false });
  });

  subTabsWrap.querySelectorAll('[data-subtab]').forEach((btn) => {
    btn.addEventListener('click', () => {
      const next = btn.dataset.subtab;
      if (next === prefs.activeSubTab) return;
      prefs.activeSubTab = next;
      updateTabButtons();
      renderSubTab(false);
    });
  });

  // Live Factors Tool subscription: smoothly update SE 2D/3D grid in-place!
  const unsubHeld =
    typeof ctx?.onHeldValuesChange === 'function'
      ? ctx.onHeldValuesChange(() => {
          if (destroyed || prefs.activeSubTab !== 'se_graphs' || numIndices.length < 2) return;
          if (heldDebounceTimer) clearTimeout(heldDebounceTimer);
          heldDebounceTimer = setTimeout(() => {
            heldDebounceTimer = null;
            if (!destroyed && prefs.activeSubTab === 'se_graphs') {
              runEvaluation({ inPlaceSeUpdate: true, fastFds: true });
            }
          }, 45);
        })
      : null;

  // Theme change sync (keeps WebGL2 3D & SVG charts crisp across Light/Dark toggle)
  const onThemeChange = (evt) => {
    if (destroyed) return;
    const nextTheme = evt?.detail?.theme || getTheme(ctx);
    if (surface3d) {
      surface3d.setTheme(nextTheme);
    }
    if (prefs.activeSubTab === 'colormap' || prefs.activeSubTab === 'fds') {
      renderSubTab(false);
    } else if (prefs.activeSubTab === 'se_graphs' && seContourHostEl && lastReport) {
      renderSeContourIntoHost(lastReport);
    }
  };
  window.addEventListener('luminadoe:theme-change', onThemeChange);

  // Initial computation
  renderSubTab(false);
  runEvaluation();

  // Teardown cleanup function returned to shell
  return function cleanupEvaluation() {
    destroyed = true;
    if (heldDebounceTimer) {
      clearTimeout(heldDebounceTimer);
      heldDebounceTimer = null;
    }
    if (snrDebounce) {
      clearTimeout(snrDebounce);
      snrDebounce = null;
    }
    evalRunner.cancel();
    if (typeof unsubHeld === 'function') {
      try {
        unsubHeld();
      } catch {
        // ignore
      }
    }
    window.removeEventListener('luminadoe:theme-change', onThemeChange);
    ctx?.setAxisRoles?.({});
    destroySurface3d();
  };
}

export default renderEvaluation;

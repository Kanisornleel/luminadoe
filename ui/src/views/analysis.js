/**
 * LuminaDOE — 7-Tab Design-Expert Analysis Workspace
 * Pure ES2022 module (Zero external dependencies).
 *
 * Exports:
 *   renderAnalysis(container, ctx) -> cleanupFn
 *
 * Tabs:
 *   1. Configure      — Response stats, SS Type (III/II/I), alpha, Blocks, Curvature
 *   2. Transform      — All 9 TransformSpecs, live Box-Cox Plot + 1-click Apply Recommended
 *   3. Fit Summary    — Sequential SS, Lack of Fit, Model Summary + 1-click Apply Suggested
 *   4. Model          — Order preset, Term chips, Hierarchy check/enforce, Auto Reduction,
 *                       Half-Normal & Pareto factorial effects screening
 *   5. ANOVA          — Smart EN/TH Alerts, Fit KPIs, ANOVA Table (Copy Word/Excel),
 *                       Coded Coefficients, Coded & Actual Equations, Post-Hoc CLD + Plot
 *   6. Diagnostics    — Grid 2x2 / All-9 / Single Enlarged across all 9 plots + Report Table
 *   7. Model Graphs   — One Factor, Interaction, Perturbation, Cube, 2D Contour, WebGL2 3D Surface
 *                       with live Factors Tool binding (70ms debounce) & zero-leak teardown
 *
 * Every JSON field name verified directly against `crates/doe_bridge/src/serialize.rs`.
 */

import { api, copyText, copyTableHtml, createLatestRunner, isAbortError } from '../api.js';
import { t, getLang, formatNum, formatP, formatPct } from '../i18n.js';
import {
  renderBoxCoxPlot,
  renderHalfNormalPlot,
  renderParetoChart,
  renderPostHocPlot,
  renderNormalPlot,
  renderScatterDiagnostic,
  renderOneFactorPlot,
  renderInteractionPlot,
  renderPerturbationPlot,
  renderCubePlot,
  renderContourPlot,
  attachChartToolbar,
} from '../charts/svg2d.js';
import { createSurface3D } from '../charts/webgl3d.js';

// Per-(design, responseIdx) UI workspace state so switching tabs feels seamless
const analysisUiCache = new WeakMap();

const STEP_TABS = [
  { id: 'configure', num: 1, key: 'step.configure' },
  { id: 'transform', num: 2, key: 'step.transform' },
  { id: 'fit_summary', num: 3, key: 'step.fitSummary' },
  { id: 'model', num: 4, key: 'step.model' },
  { id: 'anova', num: 5, key: 'step.anova' },
  { id: 'diagnostics', num: 6, key: 'step.diagnostics' },
  { id: 'model_graphs', num: 7, key: 'step.modelGraphs' },
];

const TRANSFORM_TYPES = [
  'None',
  'Sqrt',
  'NaturalLog',
  'Log10',
  'InverseSqrt',
  'Inverse',
  'Power',
  'Logit',
  'ArcSinSqrt',
];

const ORDER_OPTIONS = ['Mean', 'Linear', '2FI', 'Quadratic', 'Cubic'];

const COLORMAP_OPTIONS = [
  { value: 'design-expert', labelKey: 'graphs.colormap.designExpert' },
  { value: 'viridis', labelKey: 'graphs.colormap.viridis' },
  { value: 'plasma', labelKey: 'graphs.colormap.plasma' },
  { value: 'thermal', labelKey: 'graphs.colormap.thermal' },
];

const DIAG_PLOT_LIST = [
  { id: 'normal', key: 'diag.normalPlot' },
  { id: 'res_pred', key: 'diag.resVsPred' },
  { id: 'res_run', key: 'diag.resVsRun' },
  { id: 'res_factor', key: 'diag.resVsFactor' },
  { id: 'pred_act', key: 'diag.predVsAct' },
  { id: 'box_cox', key: 'diag.boxCox' },
  { id: 'cooks', key: 'diag.cooksD' },
  { id: 'leverage', key: 'diag.leverage' },
  { id: 'dffits_dfbetas', labelEn: 'DFFITS / DFBETAS', labelTh: 'DFFITS / DFBETAS' },
];

// ---------------------------------------------------------------------------
// Generic Utilities & Factor / ModelTerm Helpers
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

function biText(en, th) {
  return getLang() === 'th' ? th : en;
}

function postHocMethodLabel(method) {
  if (method === 'Dunnett') {
    return biText("Dunnett's Test (vs. Control)", 'Dunnett (เทียบกลุ่มควบคุม)');
  }
  if (method === 'GamesHowell') {
    return biText('Games-Howell (Unequal Variances)', 'Games-Howell (ความแปรปรวนไม่เท่ากัน)');
  }
  if (method === 'TukeyHsd' || method === 'FisherLsd' || method === 'Bonferroni') {
    return t(`postHoc.${method}`);
  }
  return String(method || '');
}

function getTheme(ctx) {
  return (
    ctx?.state?.theme ||
    (typeof document !== 'undefined' && document.documentElement?.dataset?.theme) ||
    'light'
  );
}

function sanitizeStem(name) {
  return (
    String(name || 'luminadoe')
      .toLowerCase()
      .replace(/[^a-z0-9]+/g, '_')
      .replace(/^_+|_+$/g, '') || 'luminadoe'
  );
}

function normalizeTabId(raw) {
  if (!raw) return 'anova';
  const s = String(raw).trim();
  const map = {
    configure: 'configure',
    transform: 'transform',
    fit_summary: 'fit_summary',
    fitSummary: 'fit_summary',
    fitsummary: 'fit_summary',
    model: 'model',
    anova: 'anova',
    diagnostics: 'diagnostics',
    model_graphs: 'model_graphs',
    modelGraphs: 'model_graphs',
    modelgraphs: 'model_graphs',
    graphs: 'model_graphs',
  };
  return map[s] || 'anova';
}

function isNumericFactor(f) {
  if (!f) return false;
  if (f.type) return String(f.type).toLowerCase() === 'numeric';
  if (f.kind && typeof f.kind === 'object') return 'Numeric' in f.kind;
  return isFiniteNum(f.low) && isFiniteNum(f.high);
}

function isCategoricFactor(f) {
  return Boolean(f) && !isNumericFactor(f);
}

function getFactorLevels(f) {
  if (!f) return [];
  return f.levels || f.kind?.Categoric?.levels || [];
}

function getNumericFactorIndices(design) {
  const out = [];
  (design?.factors || []).forEach((f, i) => {
    if (isNumericFactor(f)) out.push(i);
  });
  return out;
}

function getCategoricFactorIndices(design) {
  const out = [];
  (design?.factors || []).forEach((f, i) => {
    if (isCategoricFactor(f)) out.push(i);
  });
  return out;
}

function defaultHeldValues(design) {
  return (design?.factors || []).map((f) => {
    if (isNumericFactor(f)) {
      const lo = Number(f.low ?? -1);
      const hi = Number(f.high ?? 1);
      return 0.5 * (lo + hi);
    }
    const lvls = getFactorLevels(f);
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

function canonicalizeTerm(term) {
  const raw = Array.isArray(term) ? term : term?.powers || [];
  const merged = new Map();
  for (const pair of raw) {
    if (!Array.isArray(pair) || pair.length < 2) continue;
    const fi = Number(pair[0]);
    const exp = Number(pair[1]);
    if (!Number.isInteger(fi) || fi < 0 || !Number.isInteger(exp) || exp <= 0) continue;
    merged.set(fi, (merged.get(fi) || 0) + exp);
  }
  return [...merged.entries()].sort((a, b) => a[0] - b[0]);
}

function termKey(term) {
  return canonicalizeTerm(term)
    .map(([fi, exp]) => `${fi}:${exp}`)
    .join(',');
}

function termDegree(term) {
  return canonicalizeTerm(term).reduce((acc, [, exp]) => acc + exp, 0);
}

function formatTermLabel(term, factors) {
  const powers = canonicalizeTerm(term);
  if (powers.length === 0) return 'Intercept';
  const sup = { 2: '²', 3: '³', 4: '⁴' };
  return powers
    .map(([fi, exp]) => {
      const sym = factors?.[fi]?.id || String.fromCharCode(65 + fi);
      return exp === 1 ? sym : `${sym}${sup[exp] || `^${exp}`}`;
    })
    .join('');
}

function sortTermsCanonical(terms) {
  return [...terms].sort((a, b) => {
    const da = termDegree(a);
    const db = termDegree(b);
    if (da !== db) return da - db;
    const pa = canonicalizeTerm(a);
    const pb = canonicalizeTerm(b);
    // Pure linear / interactions before pure powers of same degree (Design-Expert style: AB before A^2)
    const maxEa = Math.max(0, ...pa.map(([, e]) => e));
    const maxEb = Math.max(0, ...pb.map(([, e]) => e));
    if (maxEa !== maxEb) return maxEa - maxEb;
    const len = Math.min(pa.length, pb.length);
    for (let i = 0; i < len; i++) {
      if (pa[i][0] !== pb[i][0]) return pa[i][0] - pb[i][0];
      if (pa[i][1] !== pb[i][1]) return pb[i][1] - pa[i][1];
    }
    return pa.length - pb.length;
  });
}

/**
 * Computes all proper non-empty parent divisors of a term for hierarchy checking.
 * E.g. AB -> [A, B]; A^2 -> [A]; A^2B -> [A, B, A^2, AB].
 */
function getParentTerms(term) {
  const powers = canonicalizeTerm(term);
  if (powers.length === 0) return [];
  const results = [];
  const selfKey = termKey(powers);

  function recurse(idx, current) {
    if (idx === powers.length) {
      if (current.length > 0) {
        const k = termKey(current);
        if (k !== selfKey) results.push(current.map(([f, e]) => [f, e]));
      }
      return;
    }
    const [fi, maxExp] = powers[idx];
    for (let e = 0; e <= maxExp; e++) {
      if (e > 0) current.push([fi, e]);
      recurse(idx + 1, current);
      if (e > 0) current.pop();
    }
  }
  recurse(0, []);
  return results;
}

function findMissingHierarchyParents(terms) {
  const present = new Set((terms || []).map(termKey));
  const missingMap = new Map();
  for (const term of terms || []) {
    for (const parent of getParentTerms(term)) {
      const k = termKey(parent);
      if (!present.has(k) && !missingMap.has(k)) {
        missingMap.set(k, parent);
      }
    }
  }
  return sortTermsCanonical([...missingMap.values()]);
}

function formatTransformBadge(spec) {
  if (!spec || spec.type === 'None') return t('transform.None');
  const kStr = isFiniteNum(spec.k) && Math.abs(spec.k) > 1e-12 ? ` (k=${formatNum(spec.k, 3, { trimZeros: true })})` : '';
  switch (spec.type) {
    case 'Sqrt':
      return `√(y${kStr ? ' + k' : ''})${kStr}`;
    case 'NaturalLog':
      return `ln(y${kStr ? ' + k' : ''})${kStr}`;
    case 'Log10':
      return `log₁₀(y${kStr ? ' + k' : ''})${kStr}`;
    case 'InverseSqrt':
      return `1/√(y${kStr ? ' + k' : ''})${kStr}`;
    case 'Inverse':
      return `1/(y${kStr ? ' + k' : ''})${kStr}`;
    case 'Power':
      return `Power λ=${formatNum(spec.lambda ?? 1, 2, { trimZeros: true })}${kStr}`;
    case 'Logit':
      return `Logit [${formatNum(spec.lower ?? 0, 2, { trimZeros: true })}, ${formatNum(spec.upper ?? 100, 2, { trimZeros: true })}]`;
    case 'ArcSinSqrt':
      return `ArcSin√y${kStr}`;
    default:
      return String(spec.type);
  }
}

function extractTransformK(spec) {
  if (!spec || typeof spec !== 'object') return 0;
  return isFiniteNum(spec.k) ? spec.k : 0;
}

function computeResponseSummary(design, respIdx) {
  const rows = design?.rows || [];
  let active = 0;
  let missing = 0;
  let ignored = 0;
  let centerPts = 0;
  const blocks = new Set();
  const vals = [];

  for (const r of rows) {
    if (r.ignored) {
      ignored += 1;
      continue;
    }
    blocks.add(r.block ?? 1);
    const v = r.responses?.[respIdx];
    if (isFiniteNum(v)) {
      active += 1;
      vals.push(v);
      if (String(r.point_type || '').toLowerCase() === 'center') {
        centerPts += 1;
      }
    } else {
      missing += 1;
    }
  }

  const minVal = vals.length ? Math.min(...vals) : NaN;
  const maxVal = vals.length ? Math.max(...vals) : NaN;
  const meanVal = vals.length ? vals.reduce((a, b) => a + b, 0) / vals.length : NaN;
  const ratio = isFiniteNum(minVal) && minVal > 0 && isFiniteNum(maxVal) ? maxVal / minVal : NaN;

  return {
    total: rows.length,
    active,
    missing,
    ignored,
    centerPts,
    distinctBlocks: blocks.size,
    minVal,
    maxVal,
    meanVal,
    ratio,
  };
}

function isFactorialDesignKind(kind) {
  return (
    kind === 'TwoLevelFactorial' ||
    kind === 'FractionalFactorial' ||
    kind === 'PlackettBurman'
  );
}

function getOrInitUiState(design, respIdx) {
  let byResp = analysisUiCache.get(design);
  if (!byResp) {
    byResp = new Map();
    analysisUiCache.set(design, byResp);
  }
  let ui = byResp.get(respIdx);
  const numIdx = getNumericFactorIndices(design);
  const catIdx = getCategoricFactorIndices(design);
  const totalF = design?.factors?.length || 0;

  if (!ui) {
    const defaultGraph =
      numIdx.length >= 2 ? 'surface3d' : totalF >= 2 ? 'interaction' : 'one_factor';
    ui = {
      // Tab 2 Transform
      boxCox: null,
      // Tab 3 Fit Summary
      fitSummary: null,
      // Tab 4 Model
      orderPreset:
        design.kind === 'CentralComposite' || design.kind === 'BoxBehnken'
          ? 'Quadratic'
          : totalF >= 2
            ? '2FI'
            : 'Linear',
      candidateTerms: null,
      reduceMethod: 'Backward',
      reduceCriterion: 'PValue',
      pEnter: 0.05,
      pRemove: 0.1,
      maintainHierarchy: true,
      reductionResult: null,
      showFactorialEffects: isFactorialDesignKind(design.kind),
      factorialEffects: null,
      // Tab 5 ANOVA & Post-Hoc
      anovaReport: null,
      postHocFactorIdx: catIdx.length > 0 ? catIdx[0] : null,
      postHocMethod: 'TukeyHsd',
      postHocControlLevel:
        catIdx.length > 0 ? (getFactorLevels(design.factors[catIdx[0]])[0] ?? null) : null,
      postHocReport: null,
      // Tab 6 Diagnostics
      diagReport: null,
      diagViewMode: 'grid2x2', // 'grid2x2' | 'single'
      diagGridGroup: 'core', // 'core' | 'influence' | 'all9'
      diagSinglePlot: 'normal',
      diagFactorIdx: 0,
      diagInfluenceKind: 'dffits', // 'dffits' | 'dfbetas'
      diagDfbetasColIdx: 1,
      // Tab 7 Model Graphs
      graphSubTab: defaultGraph, // 'one_factor' | 'interaction' | 'perturbation' | 'cube' | 'contour' | 'surface3d'
      graphFactorX: numIdx.length >= 2 ? numIdx[0] : 0,
      graphFactorY: numIdx.length >= 2 ? numIdx[1] : totalF > 1 ? 1 : 0,
      graphCubeX: 0,
      graphCubeY: totalF > 1 ? 1 : 0,
      graphCubeZ: totalF > 2 ? 2 : 0,
      graphOneFactorIdx: 0,
      graphInterX: 0,
      graphInterTrace: totalF > 1 ? 1 : 0,
      colormap: 'design-expert',
      showFloorContours: true,
      showWireframe: true,
      showDesignPoints: true,
      active3dPreset: 'isometric',
      contourFlags: [],
      lastDataFingerprint: '',
    };
    byResp.set(respIdx, ui);
  }
  return ui;
}

function computeDataFingerprint(design, respIdx, cfg) {
  const rows = design?.rows || [];
  let rowSig = `${rows.length}|${design?.factors?.length || 0}`;
  for (let i = 0; i < rows.length; i++) {
    const r = rows[i];
    rowSig += `;${r.ignored ? 1 : 0},${r.block ?? 1},${r.responses?.[respIdx] ?? ''},${(r.factors || []).join(',')}`;
  }
  const cfgSig = JSON.stringify({
    tr: cfg?.transform,
    tm: cfg?.terms,
    bl: cfg?.include_blocks,
    cv: cfg?.include_curvature,
    ss: cfg?.ss_type,
    al: cfg?.alpha,
  });
  return `${rowSig}#${cfgSig}`;
}

function ensureAnalysisConfig(ctx, design, respIdx) {
  const existing = ctx?.getAnalysisConfig?.(respIdx);
  if (existing && typeof existing === 'object') {
    return {
      response_index: respIdx,
      transform: existing.transform || { type: 'None' },
      terms: Array.isArray(existing.terms) ? existing.terms : [],
      include_blocks: existing.include_blocks !== undefined ? Boolean(existing.include_blocks) : true,
      include_curvature: Boolean(existing.include_curvature),
      ss_type: existing.ss_type || 'TypeIII',
      alpha: isFiniteNum(existing.alpha) ? existing.alpha : 0.05,
    };
  }
  const linearTerms = (design?.factors || []).map((_, i) => [[i, 1]]);
  const cfg = {
    response_index: respIdx,
    transform: { type: 'None' },
    terms: linearTerms,
    include_blocks: true,
    include_curvature: false,
    ss_type: 'TypeIII',
    alpha: 0.05,
  };
  ctx?.setAnalysisConfig?.(respIdx, cfg);
  return cfg;
}

// ---------------------------------------------------------------------------
// Main View Export: renderAnalysis(container, ctx)
// ---------------------------------------------------------------------------

export function renderAnalysis(container, ctx) {
  if (!container) return () => {};
  container.innerHTML = '';

  const design = ctx?.state?.design;
  if (!design || !Array.isArray(design.responses) || design.responses.length === 0) {
    const empty = document.createElement('div');
    empty.className = 'stage-content';
    empty.innerHTML = `
      <div class="glass-panel">
        <div class="empty-state">
          <h3 class="empty-state-title">${esc(
            !design ? t('app.noDesign') : biText('No Responses Defined', 'ยังไม่ได้กำหนดค่าผลตอบสนอง (Response)')
          )}</h3>
          <p>${esc(biText(
            'Create or load a design with at least one measured response to run ANOVA, Diagnostics, and 3D Model Graphs.',
            'กรุณาสร้างหรือโหลดแผนการทดลองที่มีผลตอบสนองอย่างน้อย 1 ตัวเพื่อวิเคราะห์ ANOVA, Diagnostics และกราฟ 3 มิติ'
          ))}</p>
          <button type="button" class="glass-btn-primary" data-go-wizard>${esc(t('ribbon.newDesign'))}</button>
        </div>
      </div>
    `;
    empty.querySelector('[data-go-wizard]')?.addEventListener('click', () => {
      ctx?.navigate?.('wizard');
    });
    container.appendChild(empty);
    return () => {};
  }

  const respIdx = Math.min(
    Math.max(0, Number(ctx?.state?.activeResponseIdx ?? 0) || 0),
    design.responses.length - 1
  );
  const respDef = design.responses[respIdx];
  const respTitle = respDef.units ? `${respDef.name} (${respDef.units})` : respDef.name;
  const stem = `${sanitizeStem(design.name)}_${sanitizeStem(respDef.name || respDef.id)}`;
  const ui = getOrInitUiState(design, respIdx);

  // Invalidate cached backend reports whenever Design Sheet data or AnalysisConfig changed
  const initialCfg = ensureAnalysisConfig(ctx, design, respIdx);
  const currentFp = computeDataFingerprint(design, respIdx, initialCfg);
  if (ui.lastDataFingerprint && ui.lastDataFingerprint !== currentFp) {
    ui.anovaReport = null;
    ui.fitSummary = null;
    ui.diagReport = null;
    ui.boxCox = null;
    ui.factorialEffects = null;
    ui.postHocReport = null;
    ui.reductionResult = null;
  }
  ui.lastDataFingerprint = currentFp;

  let activeTab = normalizeTabId(ctx?.state?.activeAnalysisTab || 'anova');
  if (ctx?.state) ctx.state.activeAnalysisTab = activeTab;

  let destroyed = false;
  let tabReqSeq = 0;
  let graphReqSeq = 0;
  let surface3d = null;
  let surface3dHostEl = null;
  let surface3dPairKey = null;
  let heldDebounceTimer = null;
  let lastGraphData = null;
  let activeGraphRunner = null;
  let liveModelGraphRefresh = null;

  function cancelModelGraphRunner() {
    if (heldDebounceTimer) {
      clearTimeout(heldDebounceTimer);
      heldDebounceTimer = null;
    }
    if (activeGraphRunner) {
      activeGraphRunner.cancel();
    }
  }

  function destroySurface3d() {
    if (surface3d) {
      try {
        surface3d.destroy();
      } catch {
        // ignore WebGL teardown errors
      }
      surface3d = null;
    }
    surface3dHostEl = null;
    surface3dPairKey = null;
  }

  function getConfig() {
    return ensureAnalysisConfig(ctx, design, respIdx);
  }

  function commitConfig(patch, { invalidateFit = false, invalidateEffects = false } = {}) {
    const next = { ...getConfig(), ...patch, response_index: respIdx };
    ctx?.setAnalysisConfig?.(respIdx, next);
    ui.anovaReport = null;
    ui.postHocReport = null;
    ui.diagReport = null;
    ui.boxCox = null;
    if (invalidateFit) ui.fitSummary = null;
    if (invalidateEffects) ui.factorialEffects = null;
    if (ctx?.state?.anovaCache) {
      delete ctx.state.anovaCache[respIdx];
    }
    ui.lastDataFingerprint = computeDataFingerprint(design, respIdx, next);
    updateStepperChrome();
    return next;
  }

  // Root structure
  const root = document.createElement('div');
  root.className = 'stage-content';

  // Top Liquid Glass Horizontal Stepper Ribbon
  const stepperPanel = document.createElement('div');
  stepperPanel.className = 'glass-panel';
  stepperPanel.style.padding = '10px 14px';
  stepperPanel.innerHTML = `
    <div class="flex items-center justify-between flex-wrap gap-3" style="margin-bottom: 10px;">
      <div class="flex items-center gap-2 flex-wrap">
        <span class="glass-badge badge-primary" style="font-size: var(--text-xs); padding: 3px 10px;">
          ${esc(respDef.id || `R${respIdx + 1}`)}: ${esc(respTitle)}
        </span>
        <span class="glass-badge badge-neutral" data-hdr-terms-badge></span>
        <span class="glass-badge badge-violet" data-hdr-transform-badge style="display: none;"></span>
      </div>
      <div class="flex items-center gap-2">
        ${
          design.responses.length > 1
            ? `
          <label class="text-xs text-muted" for="analysis-resp-switch">${esc(t('common.response'))}:</label>
          <select id="analysis-resp-switch" class="glass-select sm" style="width: auto; min-width: 150px;" data-resp-switch>
            ${design.responses
              .map(
                (r, idx) =>
                  `<option value="${idx}"${idx === respIdx ? ' selected' : ''}>${esc(
                    `${r.id || `R${idx + 1}`}: ${r.name}${r.units ? ` (${r.units})` : ''}`
                  )}</option>`
              )
              .join('')}
          </select>
        `
            : ''
        }
        <span class="flex items-center gap-1" data-tab-status></span>
      </div>
    </div>
    <div class="stepper-bar">
      <div class="glass-tabs" role="tablist" data-stepper-tabs style="width: 100%; justify-content: flex-start;">
        ${STEP_TABS.map(
          (st) => `
          <button type="button" class="glass-tab${activeTab === st.id ? ' active' : ''}" data-step="${st.id}" role="tab">
            <span class="step-num">${st.num}</span>
            <span>${esc(t(st.key))}</span>
          </button>
        `
        ).join('')}
      </div>
    </div>
  `;
  root.appendChild(stepperPanel);

  // Active Tab Stage Body
  const tabBody = document.createElement('div');
  tabBody.className = 'flex-col gap-4';
  root.appendChild(tabBody);

  container.appendChild(root);

  const termsBadgeEl = stepperPanel.querySelector('[data-hdr-terms-badge]');
  const transformBadgeEl = stepperPanel.querySelector('[data-hdr-transform-badge]');
  const tabStatusEl = stepperPanel.querySelector('[data-tab-status]');

  function setTabStatus(html) {
    if (tabStatusEl) tabStatusEl.innerHTML = html;
  }

  function updateStepperChrome() {
    const cfg = getConfig();
    if (termsBadgeEl) {
      termsBadgeEl.textContent = `${cfg.terms.length} ${biText('terms', 'เทอม')} · ${cfg.ss_type}`;
    }
    if (transformBadgeEl) {
      if (cfg.transform && cfg.transform.type && cfg.transform.type !== 'None') {
        transformBadgeEl.style.display = '';
        transformBadgeEl.textContent = formatTransformBadge(cfg.transform);
      } else {
        transformBadgeEl.style.display = 'none';
      }
    }
    stepperPanel.querySelectorAll('[data-step]').forEach((btn) => {
      const id = btn.dataset.step;
      btn.classList.toggle('active', id === activeTab);
    });
  }

  function switchTab(nextTabId) {
    const normalized = normalizeTabId(nextTabId);
    activeTab = normalized;
    if (ctx?.state) ctx.state.activeAnalysisTab = activeTab;
    updateStepperChrome();
    renderActiveTab();
  }

  stepperPanel.querySelectorAll('[data-step]').forEach((btn) => {
    btn.addEventListener('click', () => switchTab(btn.dataset.step));
  });

  stepperPanel.querySelector('[data-resp-switch]')?.addEventListener('change', (e) => {
    const nextIdx = parseInt(e.target.value, 10);
    if (Number.isInteger(nextIdx) && nextIdx >= 0 && nextIdx < design.responses.length) {
      if (ctx?.navigate) {
        ctx.navigate('analysis', { responseIdx: nextIdx, tab: activeTab });
      } else if (ctx?.state) {
        ctx.state.activeResponseIdx = nextIdx;
        ctx.refreshAll?.();
      }
    }
  });

  // =========================================================================
  // Tab Dispatcher
  // =========================================================================

  function renderActiveTab() {
    if (destroyed) return;
    cancelModelGraphRunner();
    activeGraphRunner = null;
    liveModelGraphRefresh = null;
    destroySurface3d();
    tabReqSeq += 1;
    tabBody.innerHTML = '';
    setTabStatus('');
    if (activeTab !== 'model_graphs') {
      ctx?.setAxisRoles?.({});
    }

    switch (activeTab) {
      case 'configure':
        renderConfigureTab();
        break;
      case 'transform':
        renderTransformTab();
        break;
      case 'fit_summary':
        renderFitSummaryTab();
        break;
      case 'model':
        renderModelTab();
        break;
      case 'anova':
        renderAnovaTab();
        break;
      case 'diagnostics':
        renderDiagnosticsTab();
        break;
      case 'model_graphs':
        renderModelGraphsTab();
        break;
      default:
        renderAnovaTab();
    }
  }

  // =========================================================================
  // TAB 1 — CONFIGURE
  // =========================================================================

  function renderConfigureTab() {
    const cfg = getConfig();
    const summary = computeResponseSummary(design, respIdx);
    const isTwoLevel = isFactorialDesignKind(design.kind);
    const ratioStatus = !isFiniteNum(summary.ratio)
      ? ''
      : summary.ratio > 10
        ? 'kpi-warn'
        : summary.ratio < 3
          ? 'kpi-good'
          : '';

    const html = document.createElement('div');
    html.className = 'flex-col gap-4';
    html.innerHTML = `
      <div class="kpi-grid">
        <div class="glass-card kpi-card kpi-primary">
          <div class="kpi-label">${esc(t('common.response'))}</div>
          <div class="kpi-value" style="font-size: 1.05rem;">${esc(respDef.name)}</div>
          <div class="kpi-sub">${esc(respDef.id || `R${respIdx + 1}`)}${respDef.units ? ` · ${esc(respDef.units)}` : ''}</div>
        </div>
        <div class="glass-card kpi-card kpi-good">
          <div class="kpi-label">${esc(biText('Active Runs', 'การทดลองที่ใช้งาน'))}</div>
          <div class="kpi-value">${summary.active} <span class="text-xs text-muted">/ ${summary.total}</span></div>
          <div class="kpi-sub">${esc(biText('Valid finite observations', 'ค่าผลตอบสนองที่สมบูรณ์'))}</div>
        </div>
        <div class="glass-card kpi-card ${summary.missing > 0 ? 'kpi-warn' : ''}">
          <div class="kpi-label">${esc(biText('Missing Runs', 'ข้อมูลว่าง (Missing)'))}</div>
          <div class="kpi-value">${summary.missing}</div>
          <div class="kpi-sub">${esc(biText('Empty response cells', 'แถวที่ยังไม่กรอกผลลัพธ์'))}</div>
        </div>
        <div class="glass-card kpi-card ${summary.ignored > 0 ? 'kpi-warn' : ''}">
          <div class="kpi-label">${esc(biText('Ignored Runs', 'แถวที่ยกเว้น (Ignored)'))}</div>
          <div class="kpi-value">${summary.ignored}</div>
          <div class="kpi-sub">${esc(biText('Excluded on Design Sheet', 'ถูกติ๊กยกเว้นในตาราง'))}</div>
        </div>
        <div class="glass-card kpi-card ${ratioStatus}">
          <div class="kpi-label">${esc(t('config.responseRange'))}</div>
          <div class="kpi-value" style="font-size: 1.05rem;">${esc(formatNum(summary.minVal, 3))} – ${esc(formatNum(summary.maxVal, 3))}</div>
          <div class="kpi-sub">Max/Min: ${isFiniteNum(summary.ratio) ? formatNum(summary.ratio, 2) : '—'}</div>
        </div>
      </div>

      <div class="glass-panel p-4 flex-col gap-4">
        <div class="view-header">
          <div>
            <h3 class="view-title" style="font-size: var(--text-lg);">${esc(t('config.title'))}</h3>
            <p class="view-subtitle">${esc(t('config.subtitle'))}</p>
          </div>
          <div class="view-actions">
            <button type="button" class="glass-btn" data-go-tab="transform">${esc(t('step.transform'))} →</button>
            <button type="button" class="glass-btn-primary" data-go-tab="anova">${esc(t('step.anova'))} →</button>
          </div>
        </div>

        <div class="form-grid">
          <div class="form-field">
            <label class="form-label" for="cfg-ss-type">${esc(t('config.ssType'))}</label>
            <select id="cfg-ss-type" class="glass-select" data-cfg="ss_type">
              <option value="TypeIII"${cfg.ss_type === 'TypeIII' ? ' selected' : ''}>${esc(t('config.typeIII'))}</option>
              <option value="TypeII"${cfg.ss_type === 'TypeII' ? ' selected' : ''}>${esc(biText('Type II (Hierarchical)', 'Type II (แบบลำดับชั้น)'))}</option>
              <option value="TypeI"${cfg.ss_type === 'TypeI' ? ' selected' : ''}>${esc(t('config.typeI'))}</option>
            </select>
            <span class="form-hint">${esc(biText(
              'Type III Partial SS matches Design-Expert default for unbalanced or RSM designs.',
              'Type III (Partial SS) เป็นค่ามาตรฐานของ Design-Expert ที่เหมาะสำหรับ RSM และข้อมูลที่ไม่สมดุล'
            ))}</span>
          </div>

          <div class="form-field">
            <label class="form-label" for="cfg-alpha">${esc(t('config.alpha'))}</label>
            <div class="flex items-center gap-2">
              <input id="cfg-alpha" type="number" class="glass-input num" data-cfg="alpha"
                min="0.001" max="0.5" step="0.01" value="${cfg.alpha}" style="max-width: 110px;" />
              <div class="glass-segmented">
                ${[0.01, 0.05, 0.1]
                  .map(
                    (a) =>
                      `<button type="button" class="glass-segmented-btn${
                        Math.abs(cfg.alpha - a) < 1e-6 ? ' active' : ''
                      }" data-alpha-preset="${a}">${a}</button>`
                  )
                  .join('')}
              </div>
            </div>
            <span class="form-hint">${esc(biText(
              'Used for ANOVA significance, confidence intervals, and post-hoc tests.',
              'ใช้กำหนดนัยสำคัญทางสถิติใน ANOVA, ช่วงความเชื่อมั่น (CI) และการทดสอบ Post-Hoc'
            ))}</span>
          </div>
        </div>

        <div class="two-col">
          <div class="glass-card p-3 flex-col gap-2">
            <label class="flex items-center gap-2" style="cursor: pointer; font-weight: 600;">
              <input type="checkbox" data-cfg="include_blocks" ${cfg.include_blocks ? 'checked' : ''} />
              <span>${esc(t('config.includeBlocks'))}</span>
              <span class="glass-badge ${summary.distinctBlocks > 1 ? 'badge-primary' : 'badge-neutral'}">
                ${summary.distinctBlocks} ${esc(biText(summary.distinctBlocks === 1 ? 'Block' : 'Blocks', 'บล็อก'))}
              </span>
            </label>
            <span class="form-hint">${esc(
              summary.distinctBlocks > 1
                ? biText(
                    'Separates block-to-block variation from residual error (recommended when runs span multiple blocks).',
                    'แยกความแปรปรวนระหว่างบล็อกออกจาก Residual Error (แนะนำเมื่อการทดลองมีหลายบล็อก)'
                  )
                : biText(
                    'Only 1 block is present in active runs; block effect adds 0 df.',
                    'มีเพียง 1 บล็อกในการทดลองที่ใช้งานอยู่ จึงไม่มีองศาอิสระของบล็อกเพิ่มเติม'
                  )
            )}</span>
          </div>

          <div class="glass-card p-3 flex-col gap-2">
            <label class="flex items-center gap-2" style="cursor: pointer; font-weight: 600;">
              <input type="checkbox" data-cfg="include_curvature" ${cfg.include_curvature ? 'checked' : ''} />
              <span>${esc(t('config.includeCurvature'))}</span>
              ${
                summary.centerPts > 0
                  ? `<span class="glass-badge badge-violet">${summary.centerPts} ${esc(biText('Center Pts', 'จุดศูนย์กลาง'))}</span>`
                  : `<span class="glass-badge badge-neutral">0 ${esc(biText('Center Pts', 'จุดศูนย์กลาง'))}</span>`
              }
            </label>
            <span class="form-hint">${esc(
              isTwoLevel && summary.centerPts > 0
                ? biText(
                    'Recommended! 2-level factorial with center points detected — tests whether quadratic curvature is significant.',
                    'แนะนำ! พบแผนแฟกทอเรียล 2 ระดับพร้อมจุดศูนย์กลาง — ช่วยทดสอบว่ามีความโค้งกำลังสองอย่างมีนัยสำคัญหรือไม่'
                  )
                : biText(
                    'Primarily used for 2-level factorial designs with center points before augmenting to RSM.',
                    'เหมาะสำหรับแผนแฟกทอเรียล 2 ระดับที่มีจุดศูนย์กลาง (Center Points) เพื่อประเมินความจำเป็นในการขยายเป็น RSM'
                  )
            )}</span>
          </div>
        </div>

        ${
          isFiniteNum(summary.ratio)
            ? `
          <div class="${summary.ratio > 10 ? 'alert-warning' : 'alert-info'}">
            <span class="alert-icon">${summary.ratio > 10 ? '⚠' : 'ℹ'}</span>
            <div class="alert-content">
              <div class="alert-title">${esc(t('config.responseRange'))}: ${formatNum(summary.ratio, 2)}</div>
              <div class="alert-body">${esc(t('config.ratioNote'))}</div>
            </div>
          </div>
        `
            : ''
        }
      </div>
    `;

    tabBody.appendChild(html);

    html.querySelector('[data-cfg="ss_type"]')?.addEventListener('change', (e) => {
      commitConfig({ ss_type: e.target.value });
      ctx?.toast?.(`SS Type → ${e.target.value}`, 'info');
    });

    const alphaInput = html.querySelector('[data-cfg="alpha"]');
    const setAlpha = (v) => {
      if (!isFiniteNum(v) || v <= 0 || v >= 1) return;
      commitConfig({ alpha: v });
      if (alphaInput) alphaInput.value = String(v);
      html.querySelectorAll('[data-alpha-preset]').forEach((b) => {
        b.classList.toggle('active', Math.abs(Number(b.dataset.alphaPreset) - v) < 1e-6);
      });
    };
    alphaInput?.addEventListener('change', (e) => setAlpha(parseFloat(e.target.value)));
    html.querySelectorAll('[data-alpha-preset]').forEach((b) => {
      b.addEventListener('click', () => setAlpha(Number(b.dataset.alphaPreset)));
    });

    html.querySelector('[data-cfg="include_blocks"]')?.addEventListener('change', (e) => {
      commitConfig({ include_blocks: e.target.checked }, { invalidateFit: true, invalidateEffects: true });
    });

    html.querySelector('[data-cfg="include_curvature"]')?.addEventListener('change', (e) => {
      commitConfig({ include_curvature: e.target.checked });
    });

    html.querySelectorAll('[data-go-tab]').forEach((b) => {
      b.addEventListener('click', () => switchTab(b.dataset.goTab));
    });
  }

  // =========================================================================
  // TAB 2 — TRANSFORM & BOX-COX
  // =========================================================================

  function renderTransformTab() {
    const cfg = getConfig();
    const summary = computeResponseSummary(design, respIdx);
    const curSpec = cfg.transform || { type: 'None' };
    const span =
      isFiniteNum(summary.maxVal) && isFiniteNum(summary.minVal)
        ? Math.max(1e-3, summary.maxVal - summary.minVal)
        : 100;

    let draftType = curSpec.type || 'None';
    let draftK = extractTransformK(curSpec);
    let draftLambda = isFiniteNum(curSpec.lambda) ? curSpec.lambda : 0.5;
    let draftLower = isFiniteNum(curSpec.lower)
      ? curSpec.lower
      : isFiniteNum(summary.minVal)
        ? Number((summary.minVal - 0.1 * span).toFixed(4))
        : 0;
    let draftUpper = isFiniteNum(curSpec.upper)
      ? curSpec.upper
      : isFiniteNum(summary.maxVal)
        ? Number((summary.maxVal + 0.1 * span).toFixed(4))
        : 100;

    const wrap = document.createElement('div');
    wrap.className = 'flex-col gap-4';
    wrap.innerHTML = `
      <div class="glass-panel p-4 flex-col gap-3">
        <div class="view-header">
          <div>
            <h3 class="view-title" style="font-size: var(--text-lg);">${esc(t('config.transform'))}</h3>
            <p class="view-subtitle">${esc(t('tooltip.boxCox'))}</p>
          </div>
          <div class="view-actions">
            <button type="button" class="glass-btn-primary" data-apply-transform>${esc(t('common.apply'))}</button>
            <button type="button" class="glass-btn" data-go-tab="fit_summary">${esc(t('step.fitSummary'))} →</button>
          </div>
        </div>

        <div class="form-grid" style="align-items: end;">
          <div class="form-field" style="grid-column: span 2;">
            <label class="form-label" for="tr-type">${esc(t('config.transform'))}</label>
            <select id="tr-type" class="glass-select" data-tr-type>
              ${TRANSFORM_TYPES.map(
                (tp) =>
                  `<option value="${tp}"${draftType === tp ? ' selected' : ''}>${esc(
                    t(`transform.${tp}`)
                  )}</option>`
              ).join('')}
            </select>
          </div>

          <div class="form-field" data-tr-k-wrap>
            <label class="form-label" for="tr-k">${esc(t('transform.constantK'))}</label>
            <input id="tr-k" type="number" class="glass-input num" step="any" value="${draftK}" data-tr-k />
          </div>

          <div class="form-field" data-tr-lam-wrap>
            <label class="form-label" for="tr-lam">${esc(t('transform.lambda'))}</label>
            <input id="tr-lam" type="number" class="glass-input num" step="0.1" min="-3" max="3" value="${draftLambda}" data-tr-lam />
          </div>

          <div class="form-field" data-tr-low-wrap>
            <label class="form-label" for="tr-low">${esc(t('transform.lowerBound'))}</label>
            <input id="tr-low" type="number" class="glass-input num" step="any" value="${draftLower}" data-tr-low />
          </div>

          <div class="form-field" data-tr-high-wrap>
            <label class="form-label" for="tr-high">${esc(t('transform.upperBound'))}</label>
            <input id="tr-high" type="number" class="glass-input num" step="any" value="${draftUpper}" data-tr-high />
          </div>
        </div>
      </div>

      <div class="flex-col gap-3" data-boxcox-region></div>
    `;
    tabBody.appendChild(wrap);

    const kWrap = wrap.querySelector('[data-tr-k-wrap]');
    const lamWrap = wrap.querySelector('[data-tr-lam-wrap]');
    const lowWrap = wrap.querySelector('[data-tr-low-wrap]');
    const highWrap = wrap.querySelector('[data-tr-high-wrap]');
    const bcRegion = wrap.querySelector('[data-boxcox-region]');

    function syncParamVisibility() {
      const needsK = ['Sqrt', 'NaturalLog', 'Log10', 'InverseSqrt', 'Inverse', 'Power', 'ArcSinSqrt'].includes(
        draftType
      );
      if (kWrap) kWrap.style.display = needsK ? '' : 'none';
      if (lamWrap) lamWrap.style.display = draftType === 'Power' ? '' : 'none';
      if (lowWrap) lowWrap.style.display = draftType === 'Logit' ? '' : 'none';
      if (highWrap) highWrap.style.display = draftType === 'Logit' ? '' : 'none';
    }

    function buildTransformSpec() {
      switch (draftType) {
        case 'None':
          return { type: 'None' };
        case 'Power':
          return { type: 'Power', lambda: draftLambda, k: draftK };
        case 'Logit':
          return { type: 'Logit', lower: draftLower, upper: draftUpper };
        default:
          return { type: draftType, k: draftK };
      }
    }

    async function loadBoxCox() {
      const seq = ++tabReqSeq;
      setTabStatus(`<span class="glass-pill"><span class="loading-spinner"></span> Box-Cox...</span>`);
      bcRegion.innerHTML = `
        <div class="glass-panel">
          <div class="empty-state"><span class="loading-spinner"></span><p>${esc(t('common.loading'))}</p></div>
        </div>
      `;

      try {
        const res = await api.computeBoxCox({
          table: design,
          config: getConfig(),
          constant_k: draftK,
        });
        if (destroyed || seq !== tabReqSeq) return;
        ui.boxCox = res;
        setTabStatus('');
        renderBoxCoxSection(res);
      } catch (err) {
        if (destroyed || seq !== tabReqSeq) return;
        setTabStatus('');
        const suggestedK =
          isFiniteNum(summary.minVal) && summary.minVal <= 0
            ? Number((Math.abs(summary.minVal) + 1).toFixed(3))
            : null;
        bcRegion.innerHTML = `
          <div class="alert-warning">
            <span class="alert-icon">⚠</span>
            <div class="alert-content">
              <div class="alert-title">${esc(biText('Box-Cox Profile Unavailable', 'ไม่สามารถคำนวณกราฟ Box-Cox ได้'))}</div>
              <div class="alert-body">${esc(String(err?.message || err))}</div>
              ${
                suggestedK !== null
                  ? `<div class="mt-2">
                      <button type="button" class="glass-btn glass-btn-sm" data-set-pos-k="${suggestedK}">
                        ${esc(biText(`Set k = ${suggestedK} so (y + k) > 0`, `ตั้งค่า k = ${suggestedK} เพื่อให้ (y + k) > 0`))}
                      </button>
                    </div>`
                  : ''
              }
            </div>
          </div>
        `;
        bcRegion.querySelector('[data-set-pos-k]')?.addEventListener('click', (e) => {
          draftK = Number(e.currentTarget.dataset.setPosK) || 1;
          const kInp = wrap.querySelector('[data-tr-k]');
          if (kInp) kInp.value = String(draftK);
          loadBoxCox();
        });
      }
    }

    function renderBoxCoxSection(bc) {
      const recSpec = bc.recommended_transform || { type: 'None' };
      const recLabel = formatTransformBadge(recSpec);
      const ciIncludesOne =
        isFiniteNum(bc.ci_low) && isFiniteNum(bc.ci_high) && bc.ci_low <= 1.0 && bc.ci_high >= 1.0;

      bcRegion.innerHTML = `
        <div class="kpi-grid">
          <div class="glass-card kpi-card">
            <div class="kpi-label">${esc(t('boxcox.currentLambda'))}</div>
            <div class="kpi-value">${esc(formatNum(bc.current_lambda, 2))}</div>
            <div class="kpi-sub">k = ${esc(formatNum(bc.constant_k, 3, { trimZeros: true }))}</div>
          </div>
          <div class="glass-card kpi-card kpi-primary">
            <div class="kpi-label">${esc(t('boxcox.bestLambda'))}</div>
            <div class="kpi-value">${esc(formatNum(bc.best_lambda, 3))}</div>
            <div class="kpi-sub">min ln(SS): ${esc(formatNum(bc.min_ln_residual, 3))}</div>
          </div>
          <div class="glass-card kpi-card ${ciIncludesOne ? 'kpi-good' : 'kpi-warn'}">
            <div class="kpi-label">${esc(t('boxcox.ci95'))}</div>
            <div class="kpi-value" style="font-size: 1.05rem;">[${esc(formatNum(bc.ci_low, 2))}, ${esc(formatNum(bc.ci_high, 2))}]</div>
            <div class="kpi-sub">${esc(
              ciIncludesOne
                ? biText('Includes λ = 1 (None OK)', 'ครอบคลุม λ = 1 (ไม่จำเป็นต้องแปลง)')
                : biText('Excludes λ = 1 (Transform advised)', 'ไม่ครอบคลุม λ = 1 (แนะนำให้แปลงข้อมูล)')
            )}</div>
          </div>
          <div class="glass-card kpi-card ${isFiniteNum(bc.ratio_max_min) && bc.ratio_max_min > 10 ? 'kpi-warn' : ''}">
            <div class="kpi-label">${esc(biText('Ratio Max / Min', 'อัตราส่วน Max / Min'))}</div>
            <div class="kpi-value">${esc(formatNum(bc.ratio_max_min, 2))}</div>
            <div class="kpi-sub">${esc(t('boxcox.recommended'))}: ${esc(recLabel)}</div>
          </div>
        </div>

        <div class="${recSpec.type === 'None' ? 'alert-good' : 'alert-info'}" style="align-items: center;">
          <span class="alert-icon">${recSpec.type === 'None' ? '✓' : '★'}</span>
          <div class="alert-content">
            <div class="alert-title">${esc(t('boxcox.recommended'))}: ${esc(recLabel)}</div>
            <div class="alert-body">${esc(t('tooltip.boxCox'))}</div>
          </div>
          <button type="button" class="glass-btn-primary glass-btn-sm" data-apply-rec>
            ${esc(t('boxcox.applyRecommended'))}
          </button>
        </div>

        <div class="chart-frame">
          <div class="chart-header">
            <div class="chart-title-group">
              <h3 class="chart-title">${esc(t('boxcox.title'))}</h3>
              <span class="chart-subtitle">${esc(respTitle)}</span>
            </div>
          </div>
          <div class="chart-svg-host" style="flex-direction: column;" data-bc-plot-host></div>
        </div>
      `;

      const host = bcRegion.querySelector('[data-bc-plot-host]');
      const svg = renderBoxCoxPlot(host, bc, { theme: getTheme(ctx), title: t('boxcox.title') });
      if (svg) attachChartToolbar(host, svg, `${stem}_box_cox`);

      bcRegion.querySelector('[data-apply-rec]')?.addEventListener('click', () => {
        const applied = { ...recSpec };
        commitConfig({ transform: applied }, { invalidateFit: true, invalidateEffects: true });
        draftType = applied.type || 'None';
        draftK = extractTransformK(applied);
        if (isFiniteNum(applied.lambda)) draftLambda = applied.lambda;
        if (isFiniteNum(applied.lower)) draftLower = applied.lower;
        if (isFiniteNum(applied.upper)) draftUpper = applied.upper;

        const sel = wrap.querySelector('[data-tr-type]');
        if (sel) sel.value = draftType;
        const kInp = wrap.querySelector('[data-tr-k]');
        if (kInp) kInp.value = String(draftK);
        const lInp = wrap.querySelector('[data-tr-lam]');
        if (lInp) lInp.value = String(draftLambda);
        syncParamVisibility();
        ctx?.toast?.(`${t('boxcox.recommended')}: ${formatTransformBadge(applied)}`, 'good');
        loadBoxCox();
      });
    }

    wrap.querySelector('[data-tr-type]')?.addEventListener('change', (e) => {
      draftType = e.target.value;
      syncParamVisibility();
    });
    wrap.querySelector('[data-tr-k]')?.addEventListener('change', (e) => {
      const v = parseFloat(e.target.value);
      if (Number.isFinite(v)) draftK = v;
    });
    wrap.querySelector('[data-tr-lam]')?.addEventListener('change', (e) => {
      const v = parseFloat(e.target.value);
      if (Number.isFinite(v)) draftLambda = v;
    });
    wrap.querySelector('[data-tr-low]')?.addEventListener('change', (e) => {
      const v = parseFloat(e.target.value);
      if (Number.isFinite(v)) draftLower = v;
    });
    wrap.querySelector('[data-tr-high]')?.addEventListener('change', (e) => {
      const v = parseFloat(e.target.value);
      if (Number.isFinite(v)) draftUpper = v;
    });

    wrap.querySelector('[data-apply-transform]')?.addEventListener('click', () => {
      const nextSpec = buildTransformSpec();
      if (nextSpec.type === 'Logit' && !(nextSpec.upper > nextSpec.lower)) {
        ctx?.toast?.(biText('Logit upper bound must be greater than lower bound.', 'ขอบเขตบนของ Logit ต้องมากกว่าขอบเขตล่าง'), 'error');
        return;
      }
      commitConfig({ transform: nextSpec }, { invalidateFit: true, invalidateEffects: true });
      ctx?.toast?.(`${t('config.transform')}: ${formatTransformBadge(nextSpec)}`, 'good');
      loadBoxCox();
    });

    wrap.querySelector('[data-go-tab]')?.addEventListener('click', (e) => {
      switchTab(e.currentTarget.dataset.goTab);
    });

    syncParamVisibility();
    loadBoxCox();
  }

  // =========================================================================
  // TAB 3 — FIT SUMMARY
  // =========================================================================

  function renderFitSummaryTab() {
    const cfg = getConfig();
    const seq = ++tabReqSeq;

    tabBody.innerHTML = `
      <div class="glass-panel">
        <div class="empty-state"><span class="loading-spinner"></span><p>${esc(t('common.loading'))}</p></div>
      </div>
    `;
    setTabStatus(`<span class="glass-pill"><span class="loading-spinner"></span> ${esc(t('step.fitSummary'))}</span>`);

    const renderSummaryData = (fs) => {
      if (destroyed) return;
      setTabStatus('');
      tabBody.innerHTML = '';

      const statusBadge = (status) => {
        if (status === 'Suggested') {
          return `<span class="glass-badge badge-good">★ ${esc(t('fit.suggested'))}</span>`;
        }
        if (status === 'Aliased') {
          return `<span class="glass-badge badge-critical">${esc(t('fit.aliased'))}</span>`;
        }
        return '<span class="text-muted">—</span>';
      };

      const applyOrder = async (orderStr) => {
        try {
          const gen = await api.generateTerms({ factors: design.factors, order: orderStr });
          commitConfig({ terms: gen.terms || [] });
          ui.orderPreset = orderStr;
          ui.candidateTerms = null;
          ctx?.toast?.(
            biText(
              `Applied ${orderStr} model (${(gen.terms || []).length} terms).`,
              `ใช้แบบจำลอง ${orderStr} (${(gen.terms || []).length} เทอม) เรียบร้อยแล้ว`
            ),
            'good'
          );
        } catch (err) {
          ctx?.toast?.(String(err?.message || err), 'error');
        }
      };

      const containerEl = document.createElement('div');
      containerEl.className = 'flex-col gap-4';

      // Suggested Order Banner
      const banner = document.createElement('div');
      banner.className = 'alert-good';
      banner.style.alignItems = 'center';
      banner.innerHTML = `
        <span class="alert-icon">★</span>
        <div class="alert-content">
          <div class="alert-title">
            ${esc(biText('Suggested Model Order', 'แบบจำลองที่แนะนำ'))}:
            <span class="mono" style="color: var(--accent-emerald);">${esc(fs.suggested_order)}</span>
          </div>
          <div class="alert-body">
            ${esc(t('fit.subtitle'))}
            ${
              fs.pure_error_df > 0
                ? ` · Pure Error df = ${fs.pure_error_df}, MS = ${formatNum(fs.pure_error_ms, 4)}`
                : ''
            }
          </div>
        </div>
        <div class="flex items-center gap-2">
          <button type="button" class="glass-btn-primary" data-apply-suggested>
            ${esc(biText(`Apply Suggested (${fs.suggested_order})`, `ใช้แบบจำลองแนะนำ (${fs.suggested_order})`))}
          </button>
          <button type="button" class="glass-btn" data-go-anova>${esc(t('step.anova'))} →</button>
        </div>
      `;
      banner.querySelector('[data-apply-suggested]')?.addEventListener('click', () => applyOrder(fs.suggested_order));
      banner.querySelector('[data-go-anova]')?.addEventListener('click', () => switchTab('anova'));
      containerEl.appendChild(banner);

      // Table 1: Sequential Model Sum of Squares [Type I]
      const t1 = document.createElement('div');
      t1.className = 'scientific-surface';
      t1.innerHTML = `
        <div class="scientific-surface-header">
          <h3 class="scientific-surface-title">${esc(t('fit.seqAnova'))}</h3>
          <button type="button" class="glass-btn glass-btn-sm" data-copy-t1>${esc(t('anova.copyTable'))}</button>
        </div>
        <div class="anova-table-wrap">
          <table class="anova-table" data-tbl-seq>
            <thead>
              <tr>
                <th>${esc(t('fit.source'))}</th>
                <th class="num">${esc(t('anova.sumOfSquares'))}</th>
                <th class="num">${esc(t('anova.df'))}</th>
                <th class="num">${esc(t('anova.meanSquare'))}</th>
                <th class="num">${esc(t('anova.fValue'))}</th>
                <th class="num">${esc(t('anova.pValue'))}</th>
                <th>${esc(t('fit.status'))}</th>
                <th class="no-print"></th>
              </tr>
            </thead>
            <tbody>
              ${
                fs.block_df > 0 && isFiniteNum(fs.block_ss)
                  ? `
                <tr class="row-block">
                  <td>${esc(t('anova.block'))}</td>
                  <td class="num">${esc(formatNum(fs.block_ss, 4))}</td>
                  <td class="num">${esc(fs.block_df)}</td>
                  <td class="num">${esc(formatNum(fs.block_ss / fs.block_df, 4))}</td>
                  <td class="num">—</td>
                  <td class="num">—</td>
                  <td>—</td>
                  <td class="no-print"></td>
                </tr>
              `
                  : ''
              }
              ${(fs.sequential_ss || [])
                .map((row) => {
                  const rowCls =
                    row.status === 'Suggested'
                      ? 'row-significant'
                      : row.status === 'Aliased'
                        ? 'row-aliased'
                        : '';
                  return `
                    <tr class="${rowCls}">
                      <td style="font-weight: ${row.status === 'Suggested' ? 700 : 500};">${esc(row.source)}</td>
                      <td class="num">${esc(formatNum(row.ss, 4))}</td>
                      <td class="num">${esc(row.df)}</td>
                      <td class="num">${esc(formatNum(row.ms, 4))}</td>
                      <td class="num">${esc(formatNum(row.f_value, 2))}</td>
                      <td class="num col-pval">${esc(formatP(row.p_value))}</td>
                      <td>${statusBadge(row.status)}</td>
                      <td class="no-print text-right">
                        ${
                          row.status !== 'Aliased'
                            ? `<button type="button" class="glass-btn glass-btn-sm" data-use-order="${esc(row.order)}">${esc(
                                t('fit.select')
                              )}</button>`
                            : ''
                        }
                      </td>
                    </tr>
                  `;
                })
                .join('')}
            </tbody>
          </table>
        </div>
      `;
      t1.querySelector('[data-copy-t1]')?.addEventListener('click', async () => {
        try {
          await copyTableHtml(t1.querySelector('[data-tbl-seq]'));
          ctx?.toast?.(t('anova.copied'), 'good');
        } catch (err) {
          ctx?.toast?.(String(err.message || err), 'error');
        }
      });
      t1.querySelectorAll('[data-use-order]').forEach((btn) => {
        btn.addEventListener('click', () => applyOrder(btn.dataset.useOrder));
      });
      containerEl.appendChild(t1);

      // Table 2: Lack of Fit Tests
      const t2 = document.createElement('div');
      t2.className = 'scientific-surface';
      t2.innerHTML = `
        <div class="scientific-surface-header">
          <h3 class="scientific-surface-title">${esc(t('fit.lofTests'))}</h3>
          <button type="button" class="glass-btn glass-btn-sm" data-copy-t2>${esc(t('anova.copyTable'))}</button>
        </div>
        <div class="anova-table-wrap">
          <table class="anova-table" data-tbl-lof>
            <thead>
              <tr>
                <th>${esc(t('fit.source'))}</th>
                <th class="num">${esc(t('anova.sumOfSquares'))}</th>
                <th class="num">${esc(t('anova.df'))}</th>
                <th class="num">${esc(t('anova.meanSquare'))}</th>
                <th class="num">${esc(t('anova.fValue'))}</th>
                <th class="num">${esc(t('anova.pValue'))}</th>
                <th>${esc(t('fit.status'))}</th>
              </tr>
            </thead>
            <tbody>
              ${(fs.lack_of_fit || [])
                .map((row) => {
                  const rowCls =
                    row.status === 'Suggested'
                      ? 'row-significant'
                      : row.status === 'Aliased'
                        ? 'row-aliased'
                        : '';
                  return `
                    <tr class="${rowCls}">
                      <td style="font-weight: ${row.status === 'Suggested' ? 700 : 500};">${esc(row.order)}</td>
                      <td class="num">${esc(formatNum(row.ss, 4))}</td>
                      <td class="num">${esc(row.df)}</td>
                      <td class="num">${esc(formatNum(row.ms, 4))}</td>
                      <td class="num">${esc(formatNum(row.f_value, 2))}</td>
                      <td class="num">${esc(formatP(row.p_value))}</td>
                      <td>${statusBadge(row.status)}</td>
                    </tr>
                  `;
                })
                .join('')}
              <tr class="row-total">
                <td>${esc(t('anova.pureError'))}</td>
                <td class="num">${esc(formatNum(fs.pure_error_ss, 4))}</td>
                <td class="num">${esc(fs.pure_error_df)}</td>
                <td class="num">${esc(formatNum(fs.pure_error_ms, 4))}</td>
                <td class="num">—</td>
                <td class="num">—</td>
                <td>—</td>
              </tr>
            </tbody>
          </table>
        </div>
      `;
      t2.querySelector('[data-copy-t2]')?.addEventListener('click', async () => {
        try {
          await copyTableHtml(t2.querySelector('[data-tbl-lof]'));
          ctx?.toast?.(t('anova.copied'), 'good');
        } catch (err) {
          ctx?.toast?.(String(err.message || err), 'error');
        }
      });
      containerEl.appendChild(t2);

      // Table 3: Model Summary Statistics
      const t3 = document.createElement('div');
      t3.className = 'scientific-surface';
      t3.innerHTML = `
        <div class="scientific-surface-header">
          <h3 class="scientific-surface-title">${esc(t('fit.modelSummary'))}</h3>
          <button type="button" class="glass-btn glass-btn-sm" data-copy-t3>${esc(t('anova.copyTable'))}</button>
        </div>
        <div class="anova-table-wrap">
          <table class="anova-table" data-tbl-summary>
            <thead>
              <tr>
                <th>${esc(t('fit.source'))}</th>
                <th class="num">${esc(t('anova.stdDev'))}</th>
                <th class="num">${esc(t('anova.r2'))}</th>
                <th class="num">${esc(t('anova.adjR2'))}</th>
                <th class="num">${esc(t('anova.predR2'))}</th>
                <th class="num">${esc(t('anova.press'))}</th>
                <th>${esc(t('fit.status'))}</th>
              </tr>
            </thead>
            <tbody>
              ${(fs.model_summary || [])
                .map((row) => {
                  const rowCls =
                    row.status === 'Suggested'
                      ? 'row-significant'
                      : row.status === 'Aliased'
                        ? 'row-aliased'
                        : '';
                  return `
                    <tr class="${rowCls}">
                      <td style="font-weight: ${row.status === 'Suggested' ? 700 : 500};">${esc(row.order)}</td>
                      <td class="num">${esc(formatNum(row.std_dev, 4))}</td>
                      <td class="num">${esc(formatNum(row.r_squared, 4))}</td>
                      <td class="num">${esc(formatNum(row.adj_r_squared, 4))}</td>
                      <td class="num">${esc(formatNum(row.pred_r_squared, 4))}</td>
                      <td class="num">${esc(formatNum(row.press, 4))}</td>
                      <td>${statusBadge(row.status)}</td>
                    </tr>
                  `;
                })
                .join('')}
            </tbody>
          </table>
        </div>
      `;
      t3.querySelector('[data-copy-t3]')?.addEventListener('click', async () => {
        try {
          await copyTableHtml(t3.querySelector('[data-tbl-summary]'));
          ctx?.toast?.(t('anova.copied'), 'good');
        } catch (err) {
          ctx?.toast?.(String(err.message || err), 'error');
        }
      });
      containerEl.appendChild(t3);

      tabBody.appendChild(containerEl);
    };

    if (ui.fitSummary) {
      renderSummaryData(ui.fitSummary);
      return;
    }

    api
      .fitSummary({
        table: design,
        response_index: respIdx,
        transform: cfg.transform,
        include_blocks: cfg.include_blocks,
      })
      .then((res) => {
        if (destroyed || seq !== tabReqSeq) return;
        ui.fitSummary = res;
        renderSummaryData(res);
      })
      .catch((err) => {
        if (destroyed || seq !== tabReqSeq) return;
        setTabStatus('');
        tabBody.innerHTML = `
          <div class="alert-critical">
            <span class="alert-icon">⚠</span>
            <div class="alert-content">
              <div class="alert-title">${esc(biText('Fit Summary Error', 'ไม่สามารถคำนวณ Fit Summary ได้'))}</div>
              <div class="alert-body">${esc(String(err?.message || err))}</div>
            </div>
          </div>
        `;
      });
  }

  // =========================================================================
  // TAB 4 — MODEL SELECTION, AUTO REDUCTION & FACTORIAL EFFECTS
  // =========================================================================

  function renderModelTab() {
    const seq = ++tabReqSeq;

    const wrap = document.createElement('div');
    wrap.className = 'flex-col gap-4';

    // Section A: Order preset + Term Chips + Hierarchy
    const termCard = document.createElement('div');
    termCard.className = 'glass-panel p-4 flex-col gap-3';
    wrap.appendChild(termCard);

    // Section B: Automatic Model Reduction
    const reduceCard = document.createElement('div');
    reduceCard.className = 'glass-panel p-4 flex-col gap-3';
    wrap.appendChild(reduceCard);

    // Section C: 2-Level Factorial Effects Screening (Half-Normal + Pareto + Table)
    const effectsCard = document.createElement('div');
    effectsCard.className = 'glass-panel p-4 flex-col gap-3';
    wrap.appendChild(effectsCard);

    tabBody.appendChild(wrap);

    function getMergedCandidateTerms() {
      const map = new Map();
      const addAll = (list) => {
        for (const tm of list || []) {
          const canon = canonicalizeTerm(tm);
          if (canon.length === 0) continue;
          const k = termKey(canon);
          if (!map.has(k)) map.set(k, canon);
        }
      };
      addAll(ui.candidateTerms);
      addAll(getConfig().terms);
      if (ui.factorialEffects?.effects) {
        addAll(ui.factorialEffects.effects.map((e) => e.term));
      }
      return sortTermsCanonical([...map.values()]);
    }

    function toggleTermInModel(term) {
      const canon = canonicalizeTerm(term);
      if (canon.length === 0) return;
      const k = termKey(canon);
      const cur = getConfig().terms || [];
      const exists = cur.some((tm) => termKey(tm) === k);
      const nextTerms = exists
        ? cur.filter((tm) => termKey(tm) !== k)
        : sortTermsCanonical([...cur, canon]);
      commitConfig({ terms: nextTerms });
      renderTermSelectorSection();
      if (ui.showFactorialEffects && ui.factorialEffects) {
        renderFactorialEffectsPlots(ui.factorialEffects);
      }
    }

    function renderTermSelectorSection() {
      const cfg = getConfig();
      const selectedSet = new Set((cfg.terms || []).map(termKey));
      const candidates = getMergedCandidateTerms();
      const missingParents = findMissingHierarchyParents(cfg.terms || []);
      const isHierarchical = missingParents.length === 0;

      // Group terms by degree for scannability
      const groups = [
        { title: biText('Main Effects (Linear)', 'อิทธิพลหลัก (Linear)'), items: candidates.filter((tm) => termDegree(tm) === 1) },
        { title: biText('2-Factor Interactions (2FI)', 'อันตรกิริยาร่วม 2 ปัจจัย (2FI)'), items: candidates.filter((tm) => termDegree(tm) === 2 && canonicalizeTerm(tm).length === 2) },
        { title: biText('Quadratic (Pure Squares)', 'พจน์กำลังสอง (Quadratic)'), items: candidates.filter((tm) => termDegree(tm) === 2 && canonicalizeTerm(tm).length === 1) },
        { title: biText('Higher-Order / Cubic', 'ลำดับสูงกว่า / Cubic'), items: candidates.filter((tm) => termDegree(tm) >= 3) },
      ].filter((g) => g.items.length > 0);

      termCard.innerHTML = `
        <div class="view-header">
          <div>
            <h3 class="view-title" style="font-size: var(--text-lg);">${esc(t('model.title'))}</h3>
            <p class="view-subtitle">${esc(t('model.clickToggle'))}</p>
          </div>
          <div class="view-actions">
            <select class="glass-select sm" style="width: 145px;" data-order-preset>
              ${ORDER_OPTIONS.map(
                (ord) =>
                  `<option value="${ord}"${ui.orderPreset === ord ? ' selected' : ''}>${esc(
                    t(`model.order.${ord}`)
                  )}</option>`
              ).join('')}
            </select>
            <button type="button" class="glass-btn glass-btn-sm" data-apply-order>${esc(t('model.resetFull'))}</button>
            <button type="button" class="glass-btn-primary glass-btn-sm" data-go-anova>${esc(t('step.anova'))} →</button>
          </div>
        </div>

        <div class="flex items-center justify-between flex-wrap gap-2">
          <div class="flex items-center gap-2 flex-wrap">
            <span class="glass-badge badge-primary">${cfg.terms.length} / ${candidates.length} ${esc(biText('terms included', 'เทอมในแบบจำลอง'))}</span>
            ${
              isHierarchical
                ? `<span class="glass-badge badge-good" title="${esc(t('tooltip.hierarchy'))}">✓ ${esc(biText('Hierarchical', 'รักษาลำดับชั้นแล้ว'))}</span>`
                : `<span class="glass-badge badge-warn" title="${esc(t('tooltip.hierarchy'))}">⚠ ${esc(
                    biText(
                      `Non-Hierarchical (missing: ${missingParents.map((p) => formatTermLabel(p, design.factors)).join(', ')})`,
                      `ไม่ครบตามลำดับชั้น (ขาด: ${missingParents.map((p) => formatTermLabel(p, design.factors)).join(', ')})`
                    )
                  )}</span>`
            }
          </div>
          ${
            !isHierarchical
              ? `<button type="button" class="glass-btn glass-btn-sm glass-btn-success" data-enforce-hierarchy>
                  ${esc(biText('Enforce Hierarchy', 'เติมเทอมหลักให้ครบลำดับชั้น'))}
                </button>`
              : ''
          }
        </div>

        <div class="scientific-surface p-3 flex-col gap-3">
          ${
            groups.length === 0
              ? `<div class="text-xs text-muted">${esc(biText('Intercept-only (Mean) model — choose an order above to add terms.', 'แบบจำลองค่าเฉลี่ย (Intercept เท่านั้น) — เลือกลำดับแบบจำลองด้านบนเพื่อเพิ่มเทอม'))}</div>`
              : groups
                  .map(
                    (g) => `
                  <div class="flex-col gap-1">
                    <div class="text-xs text-muted" style="font-weight: 600;">${esc(g.title)}</div>
                    <div class="term-checklist">
                      ${g.items
                        .map((tm) => {
                          const k = termKey(tm);
                          const lbl = formatTermLabel(tm, design.factors);
                          const isSel = selectedSet.has(k);
                          return `<button type="button" class="term-chip${isSel ? ' selected' : ''}" data-toggle-term="${esc(
                            k
                          )}">${isSel ? '✓ ' : ''}${esc(lbl)}</button>`;
                        })
                        .join('')}
                    </div>
                  </div>
                `
                  )
                  .join('')
          }
        </div>
      `;

      const termLookup = new Map(candidates.map((tm) => [termKey(tm), tm]));

      termCard.querySelector('[data-order-preset]')?.addEventListener('change', async (e) => {
        ui.orderPreset = e.target.value;
        await applyOrderPreset(ui.orderPreset);
      });
      termCard.querySelector('[data-apply-order]')?.addEventListener('click', async () => {
        await applyOrderPreset(ui.orderPreset);
      });
      termCard.querySelector('[data-go-anova]')?.addEventListener('click', () => switchTab('anova'));

      termCard.querySelector('[data-enforce-hierarchy]')?.addEventListener('click', () => {
        const cur = getConfig().terms || [];
        const merged = sortTermsCanonical([...cur, ...missingParents]);
        commitConfig({ terms: merged });
        ctx?.toast?.(
          biText(
            `Added ${missingParents.length} parent term(s) for hierarchy.`,
            `เพิ่มเทอมหลัก ${missingParents.length} เทอมเพื่อรักษาลำดับชั้นแล้ว`
          ),
          'good'
        );
        renderTermSelectorSection();
      });

      termCard.querySelectorAll('[data-toggle-term]').forEach((chip) => {
        chip.addEventListener('click', () => {
          const tm = termLookup.get(chip.dataset.toggleTerm);
          if (tm) toggleTermInModel(tm);
        });
      });
    }

    async function applyOrderPreset(order) {
      try {
        const gen = await api.generateTerms({ factors: design.factors, order });
        if (destroyed) return;
        const terms = gen.terms || [];
        commitConfig({ terms });
        // Ensure candidate pool includes at least this order
        if (!ui.candidateTerms || terms.length > ui.candidateTerms.length) {
          ui.candidateTerms = terms;
        }
        renderTermSelectorSection();
        if (ui.showFactorialEffects && ui.factorialEffects) {
          renderFactorialEffectsPlots(ui.factorialEffects);
        }
      } catch (err) {
        ctx?.toast?.(String(err?.message || err), 'error');
      }
    }

    function renderAutoReduceSection() {
      const showP = ui.reduceCriterion === 'PValue';
      const res = ui.reductionResult;

      reduceCard.innerHTML = `
        <div class="view-header">
          <div>
            <h3 class="view-title" style="font-size: var(--text-md);">${esc(t('model.autoReduce'))}</h3>
            <p class="view-subtitle">${esc(biText(
              'Iteratively prune or add terms using Backward, Forward, or Stepwise selection with optional hierarchy enforcement.',
              'คัดกรองหรือเพิ่มเทอมอัตโนมัติด้วยวิธี Backward, Forward หรือ Stepwise พร้อมรักษาลำดับชั้นแบบจำลอง'
            ))}</p>
          </div>
          <button type="button" class="glass-btn-primary" data-run-reduce>
            ${esc(t('model.runReduction'))}
          </button>
        </div>

        <div class="form-grid" style="align-items: end;">
          <div class="form-field">
            <label class="form-label">${esc(t('model.method'))}</label>
            <select class="glass-select sm" data-red="method">
              <option value="Backward"${ui.reduceMethod === 'Backward' ? ' selected' : ''}>${esc(t('model.method.Backward'))}</option>
              <option value="Forward"${ui.reduceMethod === 'Forward' ? ' selected' : ''}>${esc(t('model.method.Forward'))}</option>
              <option value="Stepwise"${ui.reduceMethod === 'Stepwise' ? ' selected' : ''}>${esc(t('model.method.Stepwise'))}</option>
            </select>
          </div>

          <div class="form-field">
            <label class="form-label">${esc(t('model.criterion'))}</label>
            <select class="glass-select sm" data-red="criterion">
              <option value="PValue"${ui.reduceCriterion === 'PValue' ? ' selected' : ''}>${esc(t('model.criterion.PValue'))}</option>
              <option value="AICc"${ui.reduceCriterion === 'AICc' ? ' selected' : ''}>${esc(t('model.criterion.AICc'))}</option>
              <option value="BIC"${ui.reduceCriterion === 'BIC' ? ' selected' : ''}>${esc(t('model.criterion.BIC'))}</option>
            </select>
          </div>

          <div class="form-field" style="display: ${showP ? '' : 'none'};" data-red-penter-wrap>
            <label class="form-label">${esc(t('model.pEnter'))}</label>
            <input type="number" class="glass-input sm num" step="0.01" min="0.001" max="0.99" value="${ui.pEnter}" data-red="p_enter" />
          </div>

          <div class="form-field" style="display: ${showP ? '' : 'none'};" data-red-premove-wrap>
            <label class="form-label">${esc(t('model.pRemove'))}</label>
            <input type="number" class="glass-input sm num" step="0.01" min="0.001" max="0.99" value="${ui.pRemove}" data-red="p_remove" />
          </div>

          <div class="form-field" style="justify-content: center;">
            <label class="flex items-center gap-2 text-xs" style="cursor: pointer; font-weight: 600; color: var(--text-secondary); min-height: 28px;" title="${esc(t('tooltip.hierarchy'))}">
              <input type="checkbox" data-red="hierarchy" ${ui.maintainHierarchy ? 'checked' : ''} />
              <span>${esc(t('model.hierarchy'))}</span>
            </label>
          </div>
        </div>

        ${
          res
            ? `
          <div class="scientific-surface">
            <div class="scientific-surface-header">
              <h4 class="scientific-surface-title">
                <span>${esc(biText('Reduction Trace', 'ลำดับขั้นตอนการลดทอนแบบจำลอง'))}</span>
                <span class="glass-badge badge-good">
                  ${(res.selected_terms || []).length} ${esc(biText('selected', 'เทอมที่เลือก'))}
                  ${
                    res.report?.fit_stats
                      ? ` · R²=${formatNum(res.report.fit_stats.r_squared, 4)} · Adj R²=${formatNum(
                          res.report.fit_stats.adj_r_squared,
                          4
                        )}`
                      : ''
                  }
                </span>
              </h4>
              <span class="text-xs text-muted">${esc(res.method)} / ${esc(res.criterion)}</span>
            </div>
            ${
              (res.steps || []).length === 0
                ? `<div class="scientific-surface-body text-xs text-muted">${esc(biText(
                    'All candidate terms met the retention criterion — no terms were added or removed.',
                    'ทุกเทอมผ่านเกณฑ์การคัดเลือกแล้ว ไม่มีการเพิ่มหรือถอดเทอมเพิ่มเติม'
                  ))}</div>`
                : `
                  <div class="stat-table-wrap">
                    <table class="stat-table">
                      <thead>
                        <tr>
                          <th class="num">#</th>
                          <th>${esc(biText('Action', 'การดำเนินการ'))}</th>
                          <th>${esc(biText('Terms Affected', 'เทอมที่เปลี่ยนแปลง'))}</th>
                          <th class="num">${esc(res.criterion)}</th>
                          <th class="num">R²</th>
                          <th class="num">Adj R²</th>
                          <th class="num">AICc</th>
                          <th class="num">BIC</th>
                        </tr>
                      </thead>
                      <tbody>
                        ${res.steps
                          .map(
                            (st) => `
                          <tr>
                            <td class="num">${esc(st.step)}</td>
                            <td>
                              <span class="glass-badge ${st.action === 'Added' ? 'badge-good' : 'badge-critical'}">
                                ${esc(st.action)}
                              </span>
                            </td>
                            <td class="mono" style="font-weight: 600;">${esc((st.terms_affected || []).join(', '))}</td>
                            <td class="num">${esc(res.criterion === 'PValue' ? formatP(st.criterion_value) : formatNum(st.criterion_value, 3))}</td>
                            <td class="num">${esc(formatNum(st.r_squared, 4))}</td>
                            <td class="num">${esc(formatNum(st.adj_r_squared, 4))}</td>
                            <td class="num">${esc(formatNum(st.aicc, 2))}</td>
                            <td class="num">${esc(formatNum(st.bic, 2))}</td>
                          </tr>
                        `
                          )
                          .join('')}
                      </tbody>
                    </table>
                  </div>
                `
            }
          </div>
        `
            : ''
        }
      `;

      reduceCard.querySelector('[data-red="method"]')?.addEventListener('change', (e) => {
        ui.reduceMethod = e.target.value;
      });
      reduceCard.querySelector('[data-red="criterion"]')?.addEventListener('change', (e) => {
        ui.reduceCriterion = e.target.value;
        const show = ui.reduceCriterion === 'PValue';
        const pE = reduceCard.querySelector('[data-red-penter-wrap]');
        const pR = reduceCard.querySelector('[data-red-premove-wrap]');
        if (pE) pE.style.display = show ? '' : 'none';
        if (pR) pR.style.display = show ? '' : 'none';
      });
      reduceCard.querySelector('[data-red="p_enter"]')?.addEventListener('change', (e) => {
        const v = parseFloat(e.target.value);
        if (Number.isFinite(v) && v > 0 && v < 1) ui.pEnter = v;
      });
      reduceCard.querySelector('[data-red="p_remove"]')?.addEventListener('change', (e) => {
        const v = parseFloat(e.target.value);
        if (Number.isFinite(v) && v > 0 && v < 1) ui.pRemove = v;
      });
      reduceCard.querySelector('[data-red="hierarchy"]')?.addEventListener('change', (e) => {
        ui.maintainHierarchy = e.target.checked;
      });

      reduceCard.querySelector('[data-run-reduce]')?.addEventListener('click', async () => {
        const btn = reduceCard.querySelector('[data-run-reduce]');
        if (btn) btn.disabled = true;
        setTabStatus(`<span class="glass-pill"><span class="loading-spinner"></span> ${esc(t('model.runReduction'))}...</span>`);
        try {
          const candidates = getMergedCandidateTerms();
          const resData = await api.reduceModel({
            table: design,
            base_config: getConfig(),
            candidate_terms: candidates.length > 0 ? candidates : getConfig().terms,
            method: ui.reduceMethod,
            criterion: ui.reduceCriterion,
            p_enter: ui.pEnter,
            p_remove: ui.pRemove,
            maintain_hierarchy: ui.maintainHierarchy,
          });
          if (destroyed) return;
          ui.reductionResult = resData;
          commitConfig({ terms: resData.selected_terms || [] });
          if (resData.report) {
            ui.anovaReport = resData.report;
            if (ctx?.state) {
              ctx.state.anovaCache = ctx.state.anovaCache || {};
              ctx.state.anovaCache[respIdx] = resData.report;
            }
          }
          setTabStatus('');
          ctx?.toast?.(
            biText(
              `Auto-reduction complete: ${(resData.selected_terms || []).length} terms retained.`,
              `ลดทอนแบบจำลองสำเร็จ: คงเหลือ ${(resData.selected_terms || []).length} เทอม`
            ),
            'good'
          );
          renderTermSelectorSection();
          renderAutoReduceSection();
        } catch (err) {
          if (destroyed) return;
          setTabStatus('');
          ctx?.toast?.(String(err?.message || err), 'error');
        } finally {
          if (btn) btn.disabled = false;
        }
      });
    }

    function renderFactorialEffectsShell() {
      effectsCard.innerHTML = `
        <div class="view-header">
          <div>
            <h3 class="view-title" style="font-size: var(--text-md);">${esc(t('model.effectsTitle'))}</h3>
            <p class="view-subtitle">${esc(biText(
              'Identify active factorial effects via Half-Normal probability plot and Pareto chart with Lenth ME/SME thresholds.',
              'คัดกรองอิทธิพลหลักและปฏิกิริยาร่วมที่สำคัญด้วยกราฟ Half-Normal และแผนภูมิ Pareto พร้อมเกณฑ์ Lenth ME/SME'
            ))}</p>
          </div>
          <div class="view-actions">
            <button type="button" class="glass-btn glass-btn-sm" data-toggle-effects>
              ${esc(
                ui.showFactorialEffects
                  ? biText('Hide Effects Screening', 'ซ่อนส่วนคัดกรองอิทธิพล')
                  : biText('Show Factorial Effects Screening', 'แสดงกราฟ Half-Normal & Pareto')
              )}
            </button>
          </div>
        </div>
        <div class="flex-col gap-3" data-effects-body></div>
      `;

      effectsCard.querySelector('[data-toggle-effects]')?.addEventListener('click', () => {
        ui.showFactorialEffects = !ui.showFactorialEffects;
        renderFactorialEffectsShell();
        if (ui.showFactorialEffects) loadFactorialEffects();
      });
    }

    function renderFactorialEffectsPlots(effReport) {
      const eBody = effectsCard.querySelector('[data-effects-body]');
      if (!eBody) return;

      const selectedLabels = new Set(
        (getConfig().terms || []).map((tm) => formatTermLabel(tm, design.factors))
      );
      const selectedKeys = new Set((getConfig().terms || []).map(termKey));

      eBody.innerHTML = `
        <div class="flex items-center justify-between flex-wrap gap-2">
          <div class="flex items-center gap-2 flex-wrap">
            <span class="glass-pill">
              ${esc(
                t('model.lenthStats', {
                  pse: formatNum(effReport.pse, 3),
                  me: formatNum(effReport.using_lenth ? effReport.me : effReport.t_limit, 3),
                  sme: formatNum(effReport.using_lenth ? effReport.sme : effReport.bonferroni_limit, 3),
                })
              )}
            </span>
            <span class="glass-badge badge-info">
              ${esc(
                effReport.using_lenth
                  ? biText("Lenth's Method (Unreplicated)", 'วิธีของ Lenth (ไม่ทำซ้ำ)')
                  : `Error df = ${formatNum(effReport.error_df, 0)}`
              )}
            </span>
          </div>
          <button type="button" class="glass-btn glass-btn-sm glass-btn-success" data-select-active-effs>
            ${esc(biText('Select All Active (> t-Limit)', 'เลือกทุกเทอมที่เกิน t-Limit'))}
          </button>
        </div>

        <div class="chart-grid-2">
          <div class="chart-frame">
            <div class="chart-header">
              <div class="chart-title-group">
                <h4 class="chart-title">${esc(t('model.halfNormal'))}</h4>
                <span class="chart-subtitle">${esc(t('model.clickToggle'))}</span>
              </div>
            </div>
            <div class="chart-svg-host" style="flex-direction: column;" data-hn-host></div>
          </div>
          <div class="chart-frame">
            <div class="chart-header">
              <div class="chart-title-group">
                <h4 class="chart-title">${esc(t('model.pareto'))}</h4>
                <span class="chart-subtitle">${esc(biText('Click any bar to toggle term in model', 'คลิกที่แท่งกราฟเพื่อเปิด/ปิดเทอม'))}</span>
              </div>
            </div>
            <div class="chart-svg-host" style="flex-direction: column;" data-pareto-host></div>
          </div>
        </div>

        <div class="scientific-surface">
          <div class="scientific-surface-header">
            <h4 class="scientific-surface-title">${esc(biText('Factorial Effects & % Contribution', 'ตารางอิทธิพลและร้อยละการมีส่วนร่วม (% Contribution)'))}</h4>
            <button type="button" class="glass-btn glass-btn-sm" data-copy-effs>${esc(t('anova.copyTable'))}</button>
          </div>
          <div class="stat-table-wrap">
            <table class="stat-table" data-tbl-effects>
              <thead>
                <tr>
                  <th class="no-print" style="width: 44px;">${esc(biText('Model', 'เลือก'))}</th>
                  <th>${esc(t('eval.term'))}</th>
                  <th class="num">${esc(biText('Effect', 'Effect'))}</th>
                  <th class="num">${esc(t('model.effect'))}</th>
                  <th class="num">${esc(t('anova.sumOfSquares'))}</th>
                  <th class="num">${esc(t('model.pctContrib'))}</th>
                  <th>${esc(biText('Status', 'สถานะ'))}</th>
                </tr>
              </thead>
              <tbody>
                ${(effReport.effects || [])
                  .slice()
                  .sort((a, b) => (b.percent_contribution || 0) - (a.percent_contribution || 0))
                  .map((row) => {
                    const k = termKey(row.term);
                    const checked = selectedKeys.has(k);
                    const statusPill = row.is_aliased
                      ? `<span class="glass-badge badge-warn">${esc(t('fit.aliased'))}</span>`
                      : row.exceeds_bonferroni
                        ? `<span class="glass-badge badge-critical">&gt; SME</span>`
                        : row.exceeds_t_limit
                          ? `<span class="glass-badge badge-good">&gt; ME / t</span>`
                          : `<span class="glass-badge badge-neutral">${esc(biText('Error Pool', 'Error Pool'))}</span>`;
                    return `
                      <tr class="${row.exceeds_t_limit ? 'row-significant' : ''}">
                        <td class="no-print text-center">
                          <input type="checkbox" data-eff-check="${esc(k)}" ${checked ? 'checked' : ''} />
                        </td>
                        <td class="mono" style="font-weight: 600;">${esc(row.label)}</td>
                        <td class="num">${esc(formatNum(row.effect, 4))}</td>
                        <td class="num">${esc(formatNum(row.std_effect, 3))}</td>
                        <td class="num">${esc(formatNum(row.ss, 4))}</td>
                        <td class="num">${esc(formatPct(row.percent_contribution, 2, false))}</td>
                        <td>${statusPill}</td>
                      </tr>
                    `;
                  })
                  .join('')}
              </tbody>
            </table>
          </div>
        </div>
      `;

      const effByKey = new Map((effReport.effects || []).map((e) => [termKey(e.term), e.term]));

      const onToggleFromChart = (effRow) => {
        if (effRow?.term) toggleTermInModel(effRow.term);
      };

      const hnHost = eBody.querySelector('[data-hn-host]');
      const hnSvg = renderHalfNormalPlot(hnHost, effReport, {
        theme: getTheme(ctx),
        selectedTerms: selectedLabels,
        onToggleTerm: onToggleFromChart,
      });
      if (hnSvg) attachChartToolbar(hnHost, hnSvg, `${stem}_half_normal`);

      const pHost = eBody.querySelector('[data-pareto-host]');
      const pSvg = renderParetoChart(pHost, effReport, {
        theme: getTheme(ctx),
        onToggleTerm: onToggleFromChart,
      });
      if (pSvg) attachChartToolbar(pHost, pSvg, `${stem}_pareto`);

      eBody.querySelector('[data-select-active-effs]')?.addEventListener('click', () => {
        const activeTerms = (effReport.effects || [])
          .filter((e) => !e.is_aliased && (e.exceeds_t_limit || e.exceeds_bonferroni))
          .map((e) => canonicalizeTerm(e.term));
        if (activeTerms.length === 0) {
          ctx?.toast?.(biText('No effects exceed the t-limit threshold.', 'ไม่มีอิทธิพลใดเกินค่าเกณฑ์ t-Limit'), 'warn');
          return;
        }
        // Automatically preserve hierarchy for selected active terms
        const missing = findMissingHierarchyParents(activeTerms);
        const finalTerms = sortTermsCanonical([...activeTerms, ...missing]);
        commitConfig({ terms: finalTerms });
        ctx?.toast?.(
          biText(
            `Selected ${activeTerms.length} active term(s)${missing.length ? ` (+${missing.length} hierarchy parents)` : ''}.`,
            `เลือก ${activeTerms.length} เทอมที่มีนัยสำคัญ${missing.length ? ` (+${missing.length} เทอมหลักตามลำดับชั้น)` : ''} แล้ว`
          ),
          'good'
        );
        renderTermSelectorSection();
        renderFactorialEffectsPlots(effReport);
      });

      eBody.querySelectorAll('[data-eff-check]').forEach((cb) => {
        cb.addEventListener('change', () => {
          const tm = effByKey.get(cb.dataset.effCheck);
          if (tm) toggleTermInModel(tm);
        });
      });

      eBody.querySelector('[data-copy-effs]')?.addEventListener('click', async () => {
        try {
          await copyTableHtml(eBody.querySelector('[data-tbl-effects]'));
          ctx?.toast?.(t('anova.copied'), 'good');
        } catch (err) {
          ctx?.toast?.(String(err.message || err), 'error');
        }
      });
    }

    async function loadFactorialEffects() {
      const eBody = effectsCard.querySelector('[data-effects-body]');
      if (!eBody) return;
      if (ui.factorialEffects) {
        renderFactorialEffectsPlots(ui.factorialEffects);
        return;
      }
      eBody.innerHTML = `<div class="empty-state" style="padding: 20px;"><span class="loading-spinner"></span><p>${esc(t('common.loading'))}</p></div>`;
      try {
        const cfg = getConfig();
        const effRes = await api.factorialEffects({
          table: design,
          response_index: respIdx,
          transform: cfg.transform,
          include_blocks: cfg.include_blocks,
          alpha: cfg.alpha,
          max_order: 4,
        });
        if (destroyed || seq !== tabReqSeq) return;
        ui.factorialEffects = effRes;
        renderTermSelectorSection();
        renderFactorialEffectsPlots(effRes);
      } catch (err) {
        if (destroyed || seq !== tabReqSeq) return;
        eBody.innerHTML = `
          <div class="alert-info">
            <span class="alert-icon">ℹ</span>
            <div class="alert-content">
              <div class="alert-title">${esc(biText('Factorial Effects Screening Unavailable', 'ไม่สามารถคำนวณอิทธิพลแฟกทอเรียลสำหรับแผนนี้'))}</div>
              <div class="alert-body">${esc(String(err?.message || err))}</div>
            </div>
          </div>
        `;
      }
    }

    // Bootstrap candidate term pool cleanly
    const initCandidateOrder =
      getNumericFactorIndices(design).length >= 1 &&
      (design.kind === 'CentralComposite' || design.kind === 'BoxBehnken' || ui.orderPreset === 'Quadratic' || ui.orderPreset === 'Cubic')
        ? ui.orderPreset === 'Cubic'
          ? 'Cubic'
          : 'Quadratic'
        : design.factors.length >= 2
          ? '2FI'
          : 'Linear';

    renderAutoReduceSection();
    renderFactorialEffectsShell();

    (async () => {
      if (!ui.candidateTerms) {
        try {
          const gen = await api.generateTerms({ factors: design.factors, order: initCandidateOrder });
          if (destroyed || seq !== tabReqSeq) return;
          ui.candidateTerms = gen.terms || [];
        } catch {
          ui.candidateTerms = getConfig().terms || [];
        }
      }
      if (destroyed || seq !== tabReqSeq) return;
      renderTermSelectorSection();
      if (ui.showFactorialEffects) {
        loadFactorialEffects();
      }
    })();
  }

  // =========================================================================
  // TAB 5 — ANOVA + COEFFICIENTS + EQUATIONS + POST-HOC CLD
  // =========================================================================

  function renderAnovaTab() {
    const cfg = getConfig();
    const seq = ++tabReqSeq;

    tabBody.innerHTML = `
      <div class="glass-panel">
        <div class="empty-state"><span class="loading-spinner"></span><p>${esc(t('common.loading'))}</p></div>
      </div>
    `;
    setTabStatus(`<span class="glass-pill"><span class="loading-spinner"></span> ANOVA...</span>`);

    const renderAnovaReport = (rep) => {
      if (destroyed) return;
      setTabStatus(`<span class="glass-badge badge-good">n = ${esc(rep.n_obs)} · ${esc(rep.ss_type)}</span>`);
      tabBody.innerHTML = '';

      const lang = getLang();
      const fs = rep.fit_stats || {};
      const out = document.createElement('div');
      out.className = 'flex-col gap-4';

      // 1. Smart EN/TH Statistical Interpretation Alerts Banner Strip
      if (Array.isArray(rep.alerts) && rep.alerts.length > 0) {
        const alertList = document.createElement('div');
        alertList.className = 'alert-list';
        const sevMap = {
          Good: { cls: 'alert-good', icon: '✓', badge: 'badge-good' },
          Info: { cls: 'alert-info', icon: 'ℹ', badge: 'badge-info' },
          Warning: { cls: 'alert-warning', icon: '⚠', badge: 'badge-warn' },
          Critical: { cls: 'alert-critical', icon: '✕', badge: 'badge-critical' },
        };
        alertList.innerHTML = rep.alerts
          .map((a) => {
            const meta = sevMap[a.severity] || sevMap.Info;
            const msg = lang === 'th' ? a.message_th || a.message_en : a.message_en || a.message_th;
            return `
              <div class="${meta.cls}">
                <span class="alert-icon">${meta.icon}</span>
                <div class="alert-content">
                  <div class="flex items-center gap-2" style="margin-bottom: 2px;">
                    <span class="glass-badge ${meta.badge}">${esc(a.severity)}</span>
                    <span class="mono text-xs text-muted">${esc(a.code)}</span>
                  </div>
                  <div class="alert-body" style="color: var(--text-primary);">${esc(msg)}</div>
                </div>
              </div>
            `;
          })
          .join('');
        out.appendChild(alertList);
      }

      // 2. Fit Statistics KPI Row
      const r2GapWarn =
        isFiniteNum(fs.adj_r_squared) &&
        isFiniteNum(fs.pred_r_squared) &&
        fs.adj_r_squared - fs.pred_r_squared > 0.2;
      const adeqGood = isFiniteNum(fs.adeq_precision) && fs.adeq_precision >= 4.0;

      const kpiGrid = document.createElement('div');
      kpiGrid.className = 'kpi-grid';
      kpiGrid.innerHTML = `
        <div class="glass-card kpi-card kpi-primary" title="${esc(t('tooltip.r2'))}">
          <div class="kpi-label">${esc(t('anova.r2'))}</div>
          <div class="kpi-value">${esc(formatNum(fs.r_squared, 4))}</div>
          <div class="kpi-sub">${esc(biText('Explained variance', 'ความแปรปรวนที่อธิบายได้'))}</div>
        </div>
        <div class="glass-card kpi-card" title="${esc(t('tooltip.adjR2'))}">
          <div class="kpi-label">${esc(t('anova.adjR2'))}</div>
          <div class="kpi-value">${esc(formatNum(fs.adj_r_squared, 4))}</div>
          <div class="kpi-sub">${esc(biText('Term-adjusted R²', 'R² ปรับตามจำนวนเทอม'))}</div>
        </div>
        <div class="glass-card kpi-card ${r2GapWarn ? 'kpi-warn' : isFiniteNum(fs.pred_r_squared) && fs.pred_r_squared >= 0.7 ? 'kpi-good' : ''}" title="${esc(t('tooltip.predR2'))}">
          <div class="kpi-label">${esc(t('anova.predR2'))}</div>
          <div class="kpi-value">${esc(formatNum(fs.pred_r_squared, 4))}</div>
          <div class="kpi-sub">${esc(r2GapWarn ? biText('Gap > 0.20 from Adj R²', 'ต่างจาก Adj R² > 0.20') : biText('Cross-validated R²', 'ความแม่นยำในการทำนาย'))}</div>
        </div>
        <div class="glass-card kpi-card ${isFiniteNum(fs.adeq_precision) ? (adeqGood ? 'kpi-good' : 'kpi-warn') : ''}" title="${esc(t('tooltip.adeqPrecision'))}">
          <div class="kpi-label">${esc(t('anova.adeqPrecision'))}</div>
          <div class="kpi-value">${esc(formatNum(fs.adeq_precision, 2))}</div>
          <div class="kpi-sub">${esc(adeqGood ? biText('Ratio > 4 (Desirable)', 'อัตราส่วน > 4 (ดี)') : biText('Target > 4.0', 'เป้าหมาย > 4.0'))}</div>
        </div>
        <div class="glass-card kpi-card">
          <div class="kpi-label">${esc(t('anova.stdDev'))}</div>
          <div class="kpi-value">${esc(formatNum(fs.std_dev, 4))}</div>
          <div class="kpi-sub">${esc(t('anova.mean'))}: ${esc(formatNum(fs.mean, 4))}</div>
        </div>
        <div class="glass-card kpi-card">
          <div class="kpi-label">${esc(t('anova.cvPct'))}</div>
          <div class="kpi-value">${esc(formatPct(fs.cv_percent, 2, false))}</div>
          <div class="kpi-sub">${esc(biText('Coeff. of Variation', 'สัมประสิทธิ์ความแปรผัน'))}</div>
        </div>
        <div class="glass-card kpi-card">
          <div class="kpi-label">${esc(t('anova.press'))}</div>
          <div class="kpi-value">${esc(formatNum(fs.press, 3))}</div>
          <div class="kpi-sub">AICc: ${esc(formatNum(fs.aicc, 2))} · BIC: ${esc(formatNum(fs.bic, 2))}</div>
        </div>
      `;
      out.appendChild(kpiGrid);

      // 3. Main ANOVA Table
      const renderAnovaRowHtml = (row, rowClass, kind = 'term') => {
        if (!row) return '';
        let cls = rowClass;
        let badge = '';

        if (row.is_aliased) {
          cls += ' row-aliased';
          badge = `<span class="glass-badge badge-warn">${esc(t('fit.aliased'))}</span>`;
        } else if (kind === 'lof') {
          if (isFiniteNum(row.p_value)) {
            if (row.significant) {
              cls += ' row-lof-sig';
              badge = `<span class="glass-badge badge-critical">${esc(t('anova.significant'))}</span>`;
            } else {
              cls += ' row-lof-ns';
              badge = `<span class="glass-badge badge-good">${esc(t('anova.notSignificant'))}</span>`;
            }
          }
        } else if (kind === 'model' || kind === 'term' || kind === 'curvature') {
          if (isFiniteNum(row.p_value)) {
            if (row.significant) {
              if (kind === 'term') cls += ' row-significant';
              badge = `<span class="glass-badge badge-sig">${esc(t('anova.significant'))}</span>`;
            } else {
              badge = `<span class="glass-badge badge-ns">${esc(t('anova.notSignificant'))}</span>`;
            }
          }
        }

        return `
          <tr class="${cls.trim()}">
            <td>${esc(row.source)}</td>
            <td class="num">${esc(formatNum(row.ss, 4))}</td>
            <td class="num">${esc(row.df)}</td>
            <td class="num">${esc(formatNum(row.ms, 4))}</td>
            <td class="num">${esc(formatNum(row.f_value, 2))}</td>
            <td class="num col-pval">${esc(formatP(row.p_value))}</td>
            <td class="col-status">${badge}</td>
          </tr>
        `;
      };

      const anovaSurface = document.createElement('div');
      anovaSurface.className = 'scientific-surface';
      anovaSurface.innerHTML = `
        <div class="scientific-surface-header">
          <h3 class="scientific-surface-title">
            <span>${esc(t('anova.tableTitle'))} — ${esc(rep.response_name)}</span>
            <span class="glass-badge badge-primary">${esc(rep.ss_type)}</span>
            <span class="glass-badge badge-neutral">α = ${esc(rep.alpha)}</span>
          </h3>
          <div class="flex items-center gap-2">
            <button type="button" class="glass-btn glass-btn-sm" data-copy-anova>
              ${esc(t('anova.copyTable'))}
            </button>
          </div>
        </div>
        <div class="anova-table-wrap">
          <table class="anova-table" data-anova-tbl>
            <thead>
              <tr>
                <th>${esc(t('anova.source'))}</th>
                <th class="num">${esc(t('anova.sumOfSquares'))}</th>
                <th class="num">${esc(t('anova.df'))}</th>
                <th class="num">${esc(t('anova.meanSquare'))}</th>
                <th class="num">${esc(t('anova.fValue'))}</th>
                <th class="num">${esc(t('anova.pValue'))}</th>
                <th>${esc(t('anova.status'))}</th>
              </tr>
            </thead>
            <tbody>
              ${renderAnovaRowHtml(rep.block_row, 'row-block', 'block')}
              ${renderAnovaRowHtml(rep.model_row, 'row-model', 'model')}
              ${(rep.term_rows || []).map((r) => renderAnovaRowHtml(r, 'row-term', 'term')).join('')}
              ${renderAnovaRowHtml(rep.curvature_row, 'row-curvature', 'curvature')}
              ${renderAnovaRowHtml(rep.residual_row, 'row-residual', 'residual')}
              ${renderAnovaRowHtml(rep.lack_of_fit_row, 'row-lof', 'lof')}
              ${renderAnovaRowHtml(rep.pure_error_row, 'row-pure-error', 'pure_error')}
              ${renderAnovaRowHtml(rep.total_row, 'row-total', 'total')}
            </tbody>
          </table>
        </div>
        ${
          Array.isArray(rep.alias_relations) && rep.alias_relations.length > 0
            ? `
          <div class="equation-note">
            <strong>${esc(t('eval.aliasesTitle'))}:</strong>
            <span class="mono">${esc(rep.alias_relations.join('  |  '))}</span>
          </div>
        `
            : ''
        }
      `;
      anovaSurface.querySelector('[data-copy-anova]')?.addEventListener('click', async () => {
        try {
          await copyTableHtml(anovaSurface.querySelector('[data-anova-tbl]'));
          ctx?.toast?.(t('anova.copied'), 'good');
        } catch (err) {
          ctx?.toast?.(String(err.message || err), 'error');
        }
      });
      out.appendChild(anovaSurface);

      // 4. Coefficients in Terms of Coded Factors Table
      const coefSurface = document.createElement('div');
      coefSurface.className = 'scientific-surface';
      coefSurface.innerHTML = `
        <div class="scientific-surface-header">
          <h3 class="scientific-surface-title">${esc(t('anova.coefficients'))}</h3>
          <button type="button" class="glass-btn glass-btn-sm" data-copy-coef>${esc(t('anova.copyTable'))}</button>
        </div>
        <div class="stat-table-wrap">
          <table class="stat-table" data-coef-tbl>
            <thead>
              <tr>
                <th>${esc(t('anova.factor'))}</th>
                <th class="num">${esc(t('anova.coefEstimate'))}</th>
                <th class="num">${esc(t('anova.df'))}</th>
                <th class="num">${esc(t('anova.stdError'))}</th>
                <th class="num">${esc(t('anova.ciLow'))}</th>
                <th class="num">${esc(t('anova.ciHigh'))}</th>
                <th class="num" title="${esc(t('tooltip.vif'))}">${esc(t('anova.vif'))}</th>
              </tr>
            </thead>
            <tbody>
              ${(rep.coefficients || [])
                .map((c) => {
                  const highVif = isFiniteNum(c.vif) && c.vif > 10;
                  const medVif = isFiniteNum(c.vif) && c.vif > 5 && c.vif <= 10;
                  const vifCell = !isFiniteNum(c.vif)
                    ? '—'
                    : highVif
                      ? `<span class="glass-badge badge-critical">${esc(formatNum(c.vif, 2))} ⚠</span>`
                      : medVif
                        ? `<span class="glass-badge badge-warn">${esc(formatNum(c.vif, 2))}</span>`
                        : esc(formatNum(c.vif, 2));
                  return `
                    <tr class="${c.is_aliased ? 'row-aliased' : highVif ? 'row-lof-sig' : ''}">
                      <td class="mono" style="font-weight: ${c.group === 'Intercept' ? 700 : 500};">
                        ${esc(c.label)}
                        ${c.is_aliased ? `<span class="glass-badge badge-warn" style="margin-left: 6px;">${esc(t('fit.aliased'))}</span>` : ''}
                      </td>
                      <td class="num">${esc(formatNum(c.estimate, 4))}</td>
                      <td class="num">${esc(c.df)}</td>
                      <td class="num">${esc(formatNum(c.std_error, 4))}</td>
                      <td class="num">${esc(formatNum(c.ci_low, 4))}</td>
                      <td class="num">${esc(formatNum(c.ci_high, 4))}</td>
                      <td class="num">${vifCell}</td>
                    </tr>
                  `;
                })
                .join('')}
            </tbody>
          </table>
        </div>
      `;
      coefSurface.querySelector('[data-copy-coef]')?.addEventListener('click', async () => {
        try {
          await copyTableHtml(coefSurface.querySelector('[data-coef-tbl]'));
          ctx?.toast?.(t('anova.copied'), 'good');
        } catch (err) {
          ctx?.toast?.(String(err.message || err), 'error');
        }
      });
      out.appendChild(coefSurface);

      // 5. Final Equations Cards (Coded & Actual)
      const actualEqs = rep.actual_equations || [];
      const allActualText = actualEqs
        .map((eq) => (eq.categoric_condition ? `[${eq.categoric_condition}]\n${eq.equation}` : eq.equation))
        .join('\n\n');

      const eqGrid = document.createElement('div');
      eqGrid.className = 'two-col';
      eqGrid.innerHTML = `
        <div class="equation-block">
          <div class="equation-header">
            <span>${esc(t('anova.codedEq'))}</span>
            <button type="button" class="glass-btn glass-btn-sm" data-copy-coded>${esc(t('anova.copyEq'))}</button>
          </div>
          <pre class="equation-code">${esc(rep.coded_equation || '—')}</pre>
          <div class="equation-note">${esc(t('anova.codedNote'))}</div>
        </div>

        <div class="equation-block">
          <div class="equation-header">
            <span>${esc(t('anova.actualEq'))}${actualEqs.length > 1 ? ` (${actualEqs.length})` : ''}</span>
            <button type="button" class="glass-btn glass-btn-sm" data-copy-actual>${esc(t('anova.copyEq'))}</button>
          </div>
          <div class="flex-col" style="max-height: 280px; overflow-y: auto;">
            ${
              actualEqs.length === 0
                ? `<pre class="equation-code">—</pre>`
                : actualEqs
                    .map(
                      (eq, idx) => `
                    <div style="${idx > 0 ? 'border-top: 1px dashed var(--sci-border);' : ''}">
                      ${
                        eq.categoric_condition
                          ? `<div class="text-xs" style="padding: 8px 14px 0; font-weight: 700; color: var(--accent-primary);">${esc(
                              eq.categoric_condition
                            )}</div>`
                          : ''
                      }
                      <pre class="equation-code">${esc(eq.equation)}</pre>
                    </div>
                  `
                    )
                    .join('')
            }
          </div>
          <div class="equation-note">${esc(t('anova.actualNote'))}</div>
        </div>
      `;
      eqGrid.querySelector('[data-copy-coded]')?.addEventListener('click', async () => {
        await copyText(rep.coded_equation || '');
        ctx?.toast?.(t('anova.copied'), 'good');
      });
      eqGrid.querySelector('[data-copy-actual]')?.addEventListener('click', async () => {
        await copyText(allActualText || '');
        ctx?.toast?.(t('anova.copied'), 'good');
      });
      out.appendChild(eqGrid);

      // 6. Post-Hoc Multiple Comparisons Panel (when design has >= 1 Categoric factor)
      const catIndices = getCategoricFactorIndices(design);
      if (catIndices.length > 0) {
        if (!catIndices.includes(ui.postHocFactorIdx)) {
          ui.postHocFactorIdx = catIndices[0];
        }
        const validPhMethods = ['TukeyHsd', 'FisherLsd', 'Bonferroni', 'Dunnett', 'GamesHowell'];
        if (!validPhMethods.includes(ui.postHocMethod)) {
          ui.postHocMethod = 'TukeyHsd';
        }

        const getActiveFactorLevels = () => {
          const f = design.factors?.[ui.postHocFactorIdx];
          const declared = getFactorLevels(f).map((lv) => String(lv));
          const activeSet = new Set();
          for (const row of design.rows || []) {
            if (row?.ignored) continue;
            const v = row?.factors?.[ui.postHocFactorIdx];
            const y = row?.responses?.[respIdx];
            if (v !== undefined && v !== null && String(v) !== '' && isFiniteNum(y)) {
              activeSet.add(String(v));
            }
          }
          if (declared.length > 0) {
            const present = declared.filter((lv) => activeSet.has(lv));
            return present.length > 0 ? present : declared;
          }
          return [...activeSet];
        };

        const phPanel = document.createElement('div');
        phPanel.className = 'glass-panel p-4 flex-col gap-3';
        phPanel.innerHTML = `
          <div class="view-header">
            <div>
              <h3 class="view-title" style="font-size: var(--text-lg);">${esc(t('postHoc.title'))}</h3>
              <p class="view-subtitle">${esc(t('postHoc.subtitle'))}</p>
            </div>
            <div class="view-actions">
              <select class="glass-select sm" style="width: auto; min-width: 150px;" data-ph-factor>
                ${catIndices
                  .map((fi) => {
                    const f = design.factors[fi];
                    return `<option value="${fi}"${ui.postHocFactorIdx === fi ? ' selected' : ''}>${esc(
                      `${f.id}: ${f.name}`
                    )}</option>`;
                  })
                  .join('')}
              </select>
              <select class="glass-select sm" style="width: auto; min-width: 210px;" data-ph-method>
                <option value="TukeyHsd"${ui.postHocMethod === 'TukeyHsd' ? ' selected' : ''}>${esc(t('postHoc.TukeyHsd'))}</option>
                <option value="FisherLsd"${ui.postHocMethod === 'FisherLsd' ? ' selected' : ''}>${esc(t('postHoc.FisherLsd'))}</option>
                <option value="Bonferroni"${ui.postHocMethod === 'Bonferroni' ? ' selected' : ''}>${esc(t('postHoc.Bonferroni'))}</option>
                <option value="Dunnett"${ui.postHocMethod === 'Dunnett' ? ' selected' : ''}>${esc(postHocMethodLabel('Dunnett'))}</option>
                <option value="GamesHowell"${ui.postHocMethod === 'GamesHowell' ? ' selected' : ''}>${esc(postHocMethodLabel('GamesHowell'))}</option>
              </select>
              <span class="flex items-center gap-1" data-ph-control-wrap></span>
            </div>
          </div>
          <div class="flex-col gap-3" data-ph-body></div>
        `;
        out.appendChild(phPanel);

        const phBody = phPanel.querySelector('[data-ph-body]');
        const methodSelectEl = phPanel.querySelector('[data-ph-method]');
        const controlWrapEl = phPanel.querySelector('[data-ph-control-wrap]');
        let phReqSeq = 0;

        const syncControlSelector = () => {
          const levels = getActiveFactorLevels();
          if (!levels.includes(ui.postHocControlLevel)) {
            ui.postHocControlLevel = levels[0] ?? null;
          }
          if (!controlWrapEl) return;
          if (ui.postHocMethod !== 'Dunnett') {
            controlWrapEl.innerHTML = '';
            return;
          }
          controlWrapEl.innerHTML = `
            <label class="flex items-center gap-1" style="font-size: var(--text-xs); color: var(--text-muted); white-space: nowrap;">
              <span>${esc(biText('Control:', 'กลุ่มควบคุม:'))}</span>
              <select class="glass-select sm" style="width: auto; min-width: 118px;" data-posthoc-control aria-label="${esc(biText('Control Level', 'ระดับกลุ่มควบคุม'))}">
                ${levels
                  .map(
                    (lv) =>
                      `<option value="${esc(lv)}"${ui.postHocControlLevel === lv ? ' selected' : ''}>${esc(lv)}</option>`
                  )
                  .join('')}
              </select>
            </label>
          `;
          controlWrapEl.querySelector('[data-posthoc-control]')?.addEventListener('change', (e) => {
            ui.postHocControlLevel = e.target.value;
            loadPostHoc();
          });
        };

        const loadPostHoc = async () => {
          const myPhSeq = ++phReqSeq;
          phBody.innerHTML = `<div class="empty-state" style="padding: 18px;"><span class="loading-spinner"></span><p>${esc(t('common.loading'))}</p></div>`;
          try {
            const payload = {
              table: design,
              config: getConfig(),
              factor_index: ui.postHocFactorIdx,
              method: ui.postHocMethod,
            };
            if (ui.postHocMethod === 'Dunnett' && ui.postHocControlLevel != null) {
              payload.control_level = ui.postHocControlLevel;
            }
            const ph = await api.postHoc(payload);
            if (destroyed || seq !== tabReqSeq || myPhSeq !== phReqSeq) return;
            ui.postHocReport = ph;

            const isDunnett = ph.method === 'Dunnett';
            const isGamesHowell = ph.method === 'GamesHowell';
            const methodLabel = postHocMethodLabel(ph.method);
            const alphaVal = isFiniteNum(ph.alpha) ? ph.alpha : 0.05;
            const ciPct = Math.round((1 - alphaVal) * 100);

            if (isDunnett && ph.control_level != null) {
              ui.postHocControlLevel = ph.control_level;
              const ctrlSel = controlWrapEl?.querySelector('[data-posthoc-control]');
              if (ctrlSel && ctrlSel.value !== ph.control_level) {
                ctrlSel.value = ph.control_level;
              }
            }

            const cldNoteText = isDunnett
              ? biText(
                  `Control = reference group (${ph.control_level || ''}); A = not significantly different from Control; B = significantly different from Control (α = ${alphaVal}).`,
                  `Control = กลุ่มอ้างอิง (${ph.control_level || ''}); A = ไม่แตกต่างจากกลุ่มควบคุมอย่างมีนัยสำคัญ; B = แตกต่างจากกลุ่มควบคุมอย่างมีนัยสำคัญ (α = ${alphaVal})`
                )
              : t('postHoc.cldNote', { alpha: alphaVal });

            const fmtDf = (d) =>
              isFiniteNum(d)
                ? Math.abs(d - Math.round(d)) < 1e-6
                  ? String(Math.round(d))
                  : formatNum(d, 1)
                : '—';
            const fmtPExpr = (p) => {
              const s = formatP(p);
              return s.startsWith('<') ? `p ${s}` : `p = ${s}`;
            };

            const vt = ph.variance_test || null;
            const vtOk = Boolean(vt?.equal_variances_assumed);
            const vtMsg = vt
              ? getLang() === 'th'
                ? vt.message_th || vt.message_en || ''
                : vt.message_en || vt.message_th || ''
              : '';
            const showSwitchGh = Boolean(vt && !vtOk && ui.postHocMethod !== 'GamesHowell');

            const varianceStripHtml = vt
              ? `
                <div class="${vtOk ? 'alert-good' : 'alert-warning'}" data-ph-variance-strip style="align-items: center; justify-content: space-between; flex-wrap: wrap; gap: 10px;">
                  <div class="flex-col gap-1" style="flex: 1; min-width: 240px;">
                    <div class="flex items-center gap-2 flex-wrap">
                      <strong style="font-size: var(--text-xs); text-transform: uppercase; letter-spacing: 0.03em; color: var(--text-secondary);">
                        ${esc(biText('Homogeneity of Variance Check', 'การตรวจสอบความเท่ากันของความแปรปรวน'))}
                      </strong>
                      <span class="glass-badge ${vtOk ? 'badge-good' : 'badge-warn'}">
                        ${esc(
                          vtOk
                            ? biText('Equal Variances OK', 'ความแปรปรวนเท่ากัน (OK)')
                            : biText('Unequal Variances (Use Games-Howell)', 'ความแปรปรวนไม่เท่ากัน (แนะนำ Games-Howell)')
                        )}
                      </span>
                    </div>
                    <div class="flex items-center gap-3 flex-wrap mono" style="font-size: var(--text-xs); color: var(--text-primary);">
                      <span>
                        <strong>Brown-Forsythe Levene:</strong>
                        F(${esc(fmtDf(vt.levene_bf_df1))}, ${esc(fmtDf(vt.levene_bf_df2))}) = ${esc(formatNum(vt.levene_bf_f, 4))}, ${esc(fmtPExpr(vt.levene_bf_p))}
                      </span>
                      <span>
                        <strong>Bartlett:</strong>
                        χ²(${esc(fmtDf(vt.bartlett_df))}) = ${esc(formatNum(vt.bartlett_chi2, 4))}, ${esc(fmtPExpr(vt.bartlett_p))}
                      </span>
                    </div>
                    ${vtMsg ? `<div style="font-size: var(--text-xs); color: var(--text-secondary);">${esc(vtMsg)}</div>` : ''}
                  </div>
                  ${
                    showSwitchGh
                      ? `<button type="button" class="glass-btn glass-btn-sm" data-switch-games-howell>${esc(
                          biText('Switch to Games-Howell', 'สลับเป็น Games-Howell')
                        )}</button>`
                      : ''
                  }
                </div>
              `
              : '';

            const critLabel = isGamesHowell
              ? biText('Mean Critical q', 'ค่าวิกฤต q เฉลี่ย')
              : isDunnett
                ? biText('Dunnett d_crit', 'ค่าวิกฤต Dunnett d')
                : biText('Critical Value', 'ค่าวิกฤต');

            const pairsTitle = isDunnett
              ? biText(
                  `Comparisons vs. Control (${ph.control_level || ''})`,
                  `การเปรียบเทียบกับกลุ่มควบคุม (${ph.control_level || ''})`
                )
              : t('postHoc.pairwise');

            const pairsArr = Array.isArray(ph.pairs) ? ph.pairs : [];

            phBody.innerHTML = `
              <div class="flex items-center gap-2 flex-wrap">
                <span class="glass-pill">${esc(methodLabel)}</span>
                ${
                  isDunnett && ph.control_level
                    ? `<span class="glass-pill">${esc(biText('Control', 'กลุ่มควบคุม'))} = <strong>${esc(ph.control_level)}</strong></span>`
                    : ''
                }
                ${
                  isGamesHowell
                    ? `<span class="glass-pill">${esc(biText('Welch-Satterthwaite df (per pair)', 'Welch-Satterthwaite df (รายคู่)'))}</span>`
                    : `<span class="glass-pill">df<sub>res</sub> = ${esc(ph.df_res)}</span>
                       <span class="glass-pill">MS<sub>res</sub> = ${esc(formatNum(ph.ms_res, 4))}</span>`
                }
                <span class="glass-pill">${esc(critLabel)} = ${esc(formatNum(ph.critical_value, 4))}</span>
                <span class="glass-pill">α = ${esc(alphaVal)}</span>
              </div>

              ${varianceStripHtml}

              <div class="two-col">
                <div class="scientific-surface">
                  <div class="scientific-surface-header">
                    <h4 class="scientific-surface-title">${esc(t('postHoc.meansTable'))}</h4>
                    <button type="button" class="glass-btn glass-btn-sm" data-copy-ph-levels>${esc(t('anova.copyTable'))}</button>
                  </div>
                  <div class="stat-table-wrap">
                    <table class="stat-table" data-tbl-ph-levels>
                      <thead>
                        <tr>
                          <th>${esc(t('postHoc.level'))}</th>
                          <th class="num">${esc(t('postHoc.n'))}</th>
                          <th class="num">LS ${esc(t('postHoc.mean'))}</th>
                          <th class="num">${esc(t('postHoc.se'))}</th>
                          <th class="num">${esc(ciPct)}% CI</th>
                          <th>${esc(t('postHoc.cldGroup'))}</th>
                        </tr>
                      </thead>
                      <tbody>
                        ${(ph.levels || [])
                          .map((lv) => {
                            const grp = lv.grouping_letters || '—';
                            const isCtrlRow =
                              grp === 'Control' || (isDunnett && ph.control_level != null && lv.level === ph.control_level);
                            const badgeCls = isCtrlRow
                              ? 'badge-violet'
                              : isDunnett && grp === 'B'
                                ? 'badge-sig'
                                : isDunnett && grp === 'A'
                                  ? 'badge-neutral'
                                  : 'badge-primary';
                            return `
                              <tr${isCtrlRow ? ' style="background: var(--accent-violet-soft);"' : ''}>
                                <td style="font-weight: 600;">${esc(lv.level)}</td>
                                <td class="num">${esc(lv.n)}</td>
                                <td class="num">${esc(formatNum(lv.ls_mean, 4))}</td>
                                <td class="num">${esc(formatNum(lv.std_error, 4))}</td>
                                <td class="num">[${esc(formatNum(lv.ci_low, 3))}, ${esc(formatNum(lv.ci_high, 3))}]</td>
                                <td>
                                  <span class="glass-badge ${badgeCls} mono" style="font-weight: 700; font-size: var(--text-xs);">
                                    ${esc(grp)}
                                  </span>
                                </td>
                              </tr>
                            `;
                          })
                          .join('')}
                      </tbody>
                    </table>
                  </div>
                  <div class="equation-note">${esc(cldNoteText)}</div>
                </div>

                <div class="chart-frame">
                  <div class="chart-header">
                    <div class="chart-title-group">
                      <h4 class="chart-title">${esc(ph.factor_name)} — ${esc(methodLabel)}</h4>
                      <span class="chart-subtitle">${esc(cldNoteText)}</span>
                    </div>
                  </div>
                  <div class="chart-svg-host" style="flex-direction: column;" data-ph-plot-host></div>
                </div>
              </div>

              <div class="scientific-surface">
                <div class="scientific-surface-header">
                  <h4 class="scientific-surface-title">${esc(pairsTitle)}</h4>
                  <button type="button" class="glass-btn glass-btn-sm" data-copy-ph-pairs>${esc(t('anova.copyTable'))}</button>
                </div>
                <div class="stat-table-wrap">
                  <table class="stat-table" data-tbl-ph-pairs>
                    <thead>
                      <tr>
                        <th>${esc(t('postHoc.pair'))}</th>
                        <th class="num">${esc(t('postHoc.meanDiff'))}</th>
                        <th class="num">${esc(t('postHoc.se'))}</th>
                        <th class="num">${esc(t('postHoc.tStat'))}</th>
                        <th class="num">${esc(t('postHoc.critDiff'))}</th>
                        <th class="num">${esc(t('postHoc.adjP'))}</th>
                        <th>${esc(t('anova.status'))}</th>
                      </tr>
                    </thead>
                    <tbody>
                      ${
                        pairsArr.length > 0
                          ? pairsArr
                              .map((pr) => {
                                const useQ = isFiniteNum(pr.q_stat);
                                const statVal = useQ ? pr.q_stat : pr.t_stat;
                                const statPrefix = useQ ? 'q=' : 't=';
                                return `
                                  <tr class="${pr.significant ? 'row-significant' : ''}">
                                    <td style="font-weight: 600;">
                                      ${esc(pr.level_a)} − ${esc(pr.level_b)}${
                                        isDunnett
                                          ? ` <span class="glass-badge badge-violet" style="margin-left: 4px; font-size: 10px;">Control</span>`
                                          : ''
                                      }
                                    </td>
                                    <td class="num">${esc(formatNum(pr.diff, 4))}</td>
                                    <td class="num">${esc(formatNum(pr.std_error, 4))}</td>
                                    <td class="num">${statPrefix}${esc(formatNum(statVal, 3))}</td>
                                    <td class="num">${esc(formatNum(pr.critical_diff, 4))}</td>
                                    <td class="num col-pval">${esc(formatP(pr.p_value))}</td>
                                    <td>
                                      <span class="glass-badge ${pr.significant ? 'badge-sig' : 'badge-ns'}">
                                        ${esc(pr.significant ? t('anova.significant') : t('anova.notSignificant'))}
                                      </span>
                                    </td>
                                  </tr>
                                `;
                              })
                              .join('')
                          : `<tr><td colspan="7" class="text-muted" style="text-align: center; padding: 12px;">${esc(
                              biText('No comparisons available.', 'ไม่มีคู่เปรียบเทียบ')
                            )}</td></tr>`
                      }
                    </tbody>
                  </table>
                </div>
              </div>
            `;

            const plotHost = phBody.querySelector('[data-ph-plot-host]');
            const phSvg = renderPostHocPlot(plotHost, ph, {
              theme: getTheme(ctx),
              title: `${ph.factor_name} — ${methodLabel}`,
              subtitle: cldNoteText,
            });
            if (phSvg) attachChartToolbar(plotHost, phSvg, `${stem}_posthoc_${sanitizeStem(ph.factor_name)}`);

            phBody.querySelector('[data-switch-games-howell]')?.addEventListener('click', () => {
              ui.postHocMethod = 'GamesHowell';
              if (methodSelectEl) methodSelectEl.value = 'GamesHowell';
              syncControlSelector();
              loadPostHoc();
            });
            phBody.querySelector('[data-copy-ph-levels]')?.addEventListener('click', async () => {
              await copyTableHtml(phBody.querySelector('[data-tbl-ph-levels]'));
              ctx?.toast?.(t('anova.copied'), 'good');
            });
            phBody.querySelector('[data-copy-ph-pairs]')?.addEventListener('click', async () => {
              await copyTableHtml(phBody.querySelector('[data-tbl-ph-pairs]'));
              ctx?.toast?.(t('anova.copied'), 'good');
            });
          } catch (err) {
            if (destroyed || seq !== tabReqSeq || myPhSeq !== phReqSeq) return;
            phBody.innerHTML = `
              <div class="alert-info">
                <span class="alert-icon">ℹ</span>
                <div class="alert-content">
                  <div class="alert-title">${esc(biText('Post-Hoc Unavailable', 'ไม่สามารถคำนวณ Post-Hoc สำหรับปัจจัยนี้'))}</div>
                  <div class="alert-body">${esc(String(err?.message || err))}</div>
                </div>
              </div>
            `;
          }
        };

        phPanel.querySelector('[data-ph-factor]')?.addEventListener('change', (e) => {
          ui.postHocFactorIdx = parseInt(e.target.value, 10);
          syncControlSelector();
          loadPostHoc();
        });
        methodSelectEl?.addEventListener('change', (e) => {
          ui.postHocMethod = e.target.value;
          syncControlSelector();
          loadPostHoc();
        });

        syncControlSelector();
        loadPostHoc();
      }

      tabBody.appendChild(out);
    };

    const cached = ui.anovaReport || ctx?.state?.anovaCache?.[respIdx];
    if (cached) {
      ui.anovaReport = cached;
      renderAnovaReport(cached);
      return;
    }

    api
      .analyzeAnova({ table: design, config: cfg })
      .then((rep) => {
        if (destroyed || seq !== tabReqSeq) return;
        ui.anovaReport = rep;
        if (ctx?.state) {
          ctx.state.anovaCache = ctx.state.anovaCache || {};
          ctx.state.anovaCache[respIdx] = rep;
        }
        renderAnovaReport(rep);
      })
      .catch((err) => {
        if (destroyed || seq !== tabReqSeq) return;
        setTabStatus('');
        tabBody.innerHTML = `
          <div class="alert-critical">
            <span class="alert-icon">⚠</span>
            <div class="alert-content">
              <div class="alert-title">${esc(biText('ANOVA Computation Error', 'ไม่สามารถคำนวณ ANOVA ได้'))}</div>
              <div class="alert-body">${esc(String(err?.message || err))}</div>
            </div>
          </div>
        `;
      });
  }

  // =========================================================================
  // TAB 6 — DIAGNOSTICS (ALL 9 CHARTS + REPORT TABLE)
  // =========================================================================

  function renderDiagnosticsTab() {
    const cfg = getConfig();
    const seq = ++tabReqSeq;

    tabBody.innerHTML = `
      <div class="glass-panel">
        <div class="empty-state"><span class="loading-spinner"></span><p>${esc(t('common.loading'))}</p></div>
      </div>
    `;
    setTabStatus(`<span class="glass-pill"><span class="loading-spinner"></span> Diagnostics...</span>`);

    // Map (std_order, run_order) -> DesignTable Row so Residuals vs Factor always resolves exact factor settings
    const designRowByOrder = new Map();
    const designRowByStd = new Map();
    for (const r of design.rows || []) {
      designRowByOrder.set(`${r.std_order}:${r.run_order}`, r);
      if (!designRowByStd.has(r.std_order)) designRowByStd.set(r.std_order, r);
    }

    function lookupDesignRow(diagRow) {
      return (
        designRowByOrder.get(`${diagRow.std_order}:${diagRow.run_order}`) ||
        designRowByStd.get(diagRow.std_order) ||
        null
      );
    }

    function pickResidual(row, useExternal) {
      if (useExternal && isFiniteNum(row.externally_studentized)) return row.externally_studentized;
      if (isFiniteNum(row.internally_studentized)) return row.internally_studentized;
      return row.residual;
    }

    function renderSingleDiagnosticChart(hostEl, diag, plotId, { enlarged = false } = {}) {
      const rows = diag.rows || [];
      const th = diag.thresholds || {};
      const theme = getTheme(ctx);
      const w = enlarged ? 780 : 600;
      const h = enlarged ? 460 : 380;
      const useExt = Boolean(diag.normal_plot_uses_external);
      const resLabel = useExt ? 'Externally Studentized Residuals' : 'Internally Studentized Residuals';

      const tLines = [];
      tLines.push({ value: 0, label: '', color: '#64748b', dashed: false, width: 1.1, isLimit: false });
      if (isFiniteNum(th.t_limit_95)) {
        tLines.push({ value: th.t_limit_95, label: '+95%', color: '#d97706', dashed: true, isLimit: false });
        tLines.push({ value: -th.t_limit_95, label: '−95%', color: '#d97706', dashed: true, isLimit: false });
      }
      if (isFiniteNum(th.t_limit_bonferroni)) {
        tLines.push({ value: th.t_limit_bonferroni, label: '+Bonf', color: '#dc2626', dashed: false, isLimit: true });
        tLines.push({ value: -th.t_limit_bonferroni, label: '−Bonf', color: '#dc2626', dashed: false, isLimit: true });
      }

      let svg = null;
      let fileTag = plotId;

      if (plotId === 'normal') {
        const outlierByRun = new Map(rows.map((r) => [`${r.std_order}:${r.run_order}`, Boolean(r.is_outlier_t)]));
        const pts = (diag.normal_plot || []).map((p) => ({
          ...p,
          is_outlier_t: outlierByRun.get(`${p.std_order}:${p.run_order}`) || false,
        }));
        svg = renderNormalPlot(
          hostEl,
          { points: pts, title: t('diag.normalPlot'), subtitle: resLabel, xLabel: resLabel },
          { theme, width: w, height: h }
        );
      } else if (plotId === 'res_pred') {
        const pts = rows.map((r) => ({
          x: r.predicted_transformed,
          y: pickResidual(r, useExt),
          run: r.run_order,
          std: r.std_order,
          isOutlier: r.is_outlier_t,
        }));
        svg = renderScatterDiagnostic(
          hostEl,
          {
            points: pts,
            title: t('diag.resVsPred'),
            subtitle: `${respTitle}`,
            xLabel: 'Predicted',
            yLabel: resLabel,
            hLines: tLines,
            colorByRun: true,
          },
          { theme, width: w, height: h }
        );
      } else if (plotId === 'res_run') {
        const pts = rows.map((r) => ({
          x: r.run_order,
          y: pickResidual(r, useExt),
          run: r.run_order,
          std: r.std_order,
          isOutlier: r.is_outlier_t,
        }));
        svg = renderScatterDiagnostic(
          hostEl,
          {
            points: pts,
            title: t('diag.resVsRun'),
            subtitle: biText('Checks time-order drift & independence', 'ตรวจสอบแนวโน้มตามลำดับการทดลอง'),
            xLabel: 'Run Number',
            yLabel: resLabel,
            hLines: tLines,
            connected: true,
            colorByRun: true,
          },
          { theme, width: w, height: h }
        );
      } else if (plotId === 'res_factor') {
        const fIdx = Math.min(Math.max(0, ui.diagFactorIdx || 0), design.factors.length - 1);
        const fDef = design.factors[fIdx];
        const isCat = isCategoricFactor(fDef);
        const levels = isCat ? getFactorLevels(fDef) : [];
        const pts = rows
          .map((r) => {
            const dRow = lookupDesignRow(r);
            const rawVal = dRow?.factors?.[fIdx];
            let xVal = NaN;
            let lbl = '';
            if (isCat) {
              const sVal = String(rawVal ?? '');
              xVal = levels.indexOf(sVal);
              if (xVal < 0) xVal = 0;
              lbl = sVal;
            } else {
              xVal = Number(rawVal);
            }
            return {
              x: xVal,
              y: pickResidual(r, useExt),
              run: r.run_order,
              std: r.std_order,
              label: lbl,
              isOutlier: r.is_outlier_t,
            };
          })
          .filter((p) => isFiniteNum(p.x));

        const sub = isCat
          ? levels.map((lv, i) => `${i}=${lv}`).join(' · ')
          : `${fDef.id}: ${fDef.name}${fDef.units ? ` (${fDef.units})` : ''}`;
        fileTag = `res_vs_${sanitizeStem(fDef.id || fDef.name)}`;
        svg = renderScatterDiagnostic(
          hostEl,
          {
            points: pts,
            title: `${t('diag.resVsFactor')}: ${fDef.id}: ${fDef.name}`,
            subtitle: sub,
            xLabel: isCat ? `${fDef.name} (Level Index)` : `${fDef.id}: ${fDef.name}${fDef.units ? ` (${fDef.units})` : ''}`,
            yLabel: resLabel,
            hLines: tLines,
            colorByRun: true,
          },
          { theme, width: w, height: h }
        );
      } else if (plotId === 'pred_act') {
        const pts = rows.map((r) => ({
          x: r.actual_raw,
          y: r.predicted_raw,
          run: r.run_order,
          std: r.std_order,
          isOutlier: r.is_outlier_t,
        }));
        svg = renderScatterDiagnostic(
          hostEl,
          {
            points: pts,
            title: t('diag.predVsAct'),
            subtitle: `${respTitle}`,
            xLabel: `Actual (${respDef.name})`,
            yLabel: `Predicted (${respDef.name})`,
            diagonal: true,
            colorByRun: true,
          },
          { theme, width: w, height: h }
        );
      } else if (plotId === 'box_cox') {
        if (diag.box_cox) {
          svg = renderBoxCoxPlot(hostEl, diag.box_cox, { theme, width: w, height: h, title: t('diag.boxCox') });
        } else {
          hostEl.innerHTML = `
            <div class="empty-state" style="padding: 28px;">
              <p>${esc(biText(
                'Box-Cox plot requires positive response values (y + k > 0). Adjust constant k in the Transform tab.',
                'กราฟ Box-Cox ต้องการค่าผลตอบสนองที่เป็นบวก (y + k > 0) สามารถปรับค่าคงที่ k ได้ในแท็บ Transform'
              ))}</p>
            </div>
          `;
        }
      } else if (plotId === 'cooks') {
        const pts = rows.map((r) => ({
          x: r.run_order,
          y: r.cooks_distance,
          run: r.run_order,
          std: r.std_order,
          isOutlier: r.is_influential_cook,
        }));
        const hLines = [];
        if (isFiniteNum(th.cooks_soft_limit)) {
          hLines.push({ value: th.cooks_soft_limit, label: '4/n', color: '#d97706', dashed: true, isLimit: false });
        }
        if (isFiniteNum(th.cooks_limit)) {
          hLines.push({ value: th.cooks_limit, label: 'Limit', color: '#dc2626', dashed: false, isLimit: true });
        }
        svg = renderScatterDiagnostic(
          hostEl,
          {
            points: pts,
            title: t('diag.cooksD'),
            subtitle: biText('Overall influence of each run on fitted regression', 'วัดอิทธิพลโดยรวมของแต่ละจุดข้อมูลต่อสมการถดถอย'),
            xLabel: 'Run Number',
            yLabel: "Cook's Distance",
            hLines,
            lollipop: true,
          },
          { theme, width: w, height: h }
        );
      } else if (plotId === 'leverage') {
        const pts = rows.map((r) => ({
          x: r.run_order,
          y: r.leverage,
          run: r.run_order,
          std: r.std_order,
          isOutlier: r.is_high_leverage,
        }));
        const hLines = [];
        if (isFiniteNum(th.average_leverage)) {
          hLines.push({ value: th.average_leverage, label: 'Avg (p/n)', color: '#0284c7', dashed: true, isLimit: false });
        }
        if (isFiniteNum(th.leverage_limit)) {
          hLines.push({ value: th.leverage_limit, label: '2p/n', color: '#dc2626', dashed: false, isLimit: true });
        }
        svg = renderScatterDiagnostic(
          hostEl,
          {
            points: pts,
            title: t('diag.leverage'),
            subtitle: biText('Potential of a design point to pull the fitted surface', 'ศักยภาพของจุดการทดลองในการดึงพื้นผิวแบบจำลอง'),
            xLabel: 'Run Number',
            yLabel: 'Leverage (h_ii)',
            hLines,
            lollipop: true,
          },
          { theme, width: w, height: h }
        );
      } else if (plotId === 'dffits_dfbetas') {
        const colLabels = diag.column_labels || [];
        if (ui.diagInfluenceKind === 'dfbetas' && colLabels.length > 0) {
          const cIdx = Math.min(Math.max(0, ui.diagDfbetasColIdx || 0), colLabels.length - 1);
          const colName = colLabels[cIdx];
          const pts = rows.map((r) => {
            const val = r.dfbetas?.[cIdx];
            return {
              x: r.run_order,
              y: val,
              run: r.run_order,
              std: r.std_order,
              isOutlier: isFiniteNum(val) && isFiniteNum(th.dfbetas_limit) && Math.abs(val) > th.dfbetas_limit,
            };
          });
          const hLines = [{ value: 0, label: '', color: '#64748b', dashed: false, isLimit: false }];
          if (isFiniteNum(th.dfbetas_limit)) {
            hLines.push({ value: th.dfbetas_limit, label: '+2/√n', color: '#dc2626', dashed: true, isLimit: true });
            hLines.push({ value: -th.dfbetas_limit, label: '−2/√n', color: '#dc2626', dashed: true, isLimit: true });
          }
          fileTag = `dfbetas_${sanitizeStem(colName)}`;
          svg = renderScatterDiagnostic(
            hostEl,
            {
              points: pts,
              title: `${t('diag.dfbetas')} — ${colName}`,
              subtitle: biText('Influence of each run on individual coefficient β_j', 'อิทธิพลของแต่ละการทดลองต่อสัมประสิทธิ์แต่ละตัว'),
              xLabel: 'Run Number',
              yLabel: `DFBETAS (${colName})`,
              hLines,
              lollipop: true,
            },
            { theme, width: w, height: h }
          );
        } else {
          const pts = rows.map((r) => ({
            x: r.run_order,
            y: r.dffits,
            run: r.run_order,
            std: r.std_order,
            isOutlier: r.is_influential_dffits,
          }));
          const hLines = [{ value: 0, label: '', color: '#64748b', dashed: false, isLimit: false }];
          if (isFiniteNum(th.dffits_limit)) {
            hLines.push({ value: th.dffits_limit, label: '+Limit', color: '#dc2626', dashed: true, isLimit: true });
            hLines.push({ value: -th.dffits_limit, label: '−Limit', color: '#dc2626', dashed: true, isLimit: true });
          }
          fileTag = 'dffits';
          svg = renderScatterDiagnostic(
            hostEl,
            {
              points: pts,
              title: t('diag.dffits'),
              subtitle: biText('Change in predicted value when run i is omitted', 'การเปลี่ยนแปลงของค่าทำนายเมื่อตัดจุดการทดลองนั้นออก'),
              xLabel: 'Run Number',
              yLabel: 'DFFITS',
              hLines,
              lollipop: true,
            },
            { theme, width: w, height: h }
          );
        }
      }

      if (svg) {
        attachChartToolbar(hostEl, svg, `${stem}_diag_${fileTag}`);
      }
    }

    const renderDiagContent = (diag) => {
      if (destroyed) return;
      const rows = diag.rows || [];
      const th = diag.thresholds || {};
      const colLabels = diag.column_labels || [];
      if (ui.diagDfbetasColIdx >= colLabels.length) {
        ui.diagDfbetasColIdx = colLabels.length > 1 ? 1 : 0;
      }

      const flaggedCount = rows.filter(
        (r) => r.is_outlier_t || r.is_high_leverage || r.is_influential_cook || r.is_influential_dffits
      ).length;

      setTabStatus(
        flaggedCount > 0
          ? `<span class="glass-badge badge-warn">⚠ ${flaggedCount} ${esc(biText('flagged runs', 'จุดที่ควรตรวจสอบ'))}</span>`
          : `<span class="glass-badge badge-good">✓ ${esc(biText('No Outliers Flagged', 'ไม่พบค่าผิดปกติ'))}</span>`
      );
      tabBody.innerHTML = '';

      const out = document.createElement('div');
      out.className = 'flex-col gap-4';

      // Controls Bar
      const ctrl = document.createElement('div');
      ctrl.className = 'glass-panel p-3 flex-col gap-3';
      ctrl.innerHTML = `
        <div class="flex items-center justify-between flex-wrap gap-3">
          <div class="flex items-center gap-2 flex-wrap">
            <div class="glass-segmented" data-diag-mode>
              <button type="button" class="glass-segmented-btn${ui.diagViewMode === 'grid2x2' ? ' active' : ''}" data-mode="grid2x2">
                ${esc(biText('Grid 2×2 Overview', 'มุมมองตาราง 2×2'))}
              </button>
              <button type="button" class="glass-segmented-btn${ui.diagViewMode === 'single' ? ' active' : ''}" data-mode="single">
                ${esc(biText('Single Enlarged Plot', 'ขยายกราฟเดี่ยว'))}
              </button>
            </div>

            ${
              ui.diagViewMode === 'grid2x2'
                ? `
              <div class="glass-segmented" data-diag-group>
                <button type="button" class="glass-segmented-btn${ui.diagGridGroup === 'core' ? ' active' : ''}" data-group="core">
                  ${esc(biText('Core Residuals (4)', 'กราฟหลัก (4)'))}
                </button>
                <button type="button" class="glass-segmented-btn${ui.diagGridGroup === 'influence' ? ' active' : ''}" data-group="influence">
                  ${esc(biText('Transform & Influence (4)', 'Box-Cox & จุดอิทธิพล (4)'))}
                </button>
                <button type="button" class="glass-segmented-btn${ui.diagGridGroup === 'all9' ? ' active' : ''}" data-group="all9">
                  ${esc(biText('All 9 Plots', 'แสดงครบทั้ง 9 กราฟ'))}
                </button>
              </div>
            `
                : `
              <select class="glass-select sm" style="width: auto; min-width: 210px;" data-diag-single>
                ${DIAG_PLOT_LIST.map((p) => {
                  const lbl = p.key ? t(p.key) : biText(p.labelEn, p.labelTh);
                  return `<option value="${p.id}"${ui.diagSinglePlot === p.id ? ' selected' : ''}>${esc(lbl)}</option>`;
                }).join('')}
              </select>
            `
            }
          </div>

          <div class="flex items-center gap-2 flex-wrap">
            <label class="text-xs text-muted">${esc(t('diag.selectFactor'))}:</label>
            <select class="glass-select sm" style="width: auto; min-width: 130px;" data-diag-factor>
              ${design.factors
                .map(
                  (f, idx) =>
                    `<option value="${idx}"${ui.diagFactorIdx === idx ? ' selected' : ''}>${esc(`${f.id}: ${f.name}`)}</option>`
                )
                .join('')}
            </select>

            <div class="glass-segmented" data-diag-inf-kind>
              <button type="button" class="glass-segmented-btn${ui.diagInfluenceKind === 'dffits' ? ' active' : ''}" data-inf="dffits">DFFITS</button>
              <button type="button" class="glass-segmented-btn${ui.diagInfluenceKind === 'dfbetas' ? ' active' : ''}" data-inf="dfbetas">DFBETAS</button>
            </div>

            ${
              ui.diagInfluenceKind === 'dfbetas' && colLabels.length > 0
                ? `
              <select class="glass-select sm" style="width: auto; min-width: 115px;" data-diag-dfbetas-col>
                ${colLabels
                  .map(
                    (lbl, idx) =>
                      `<option value="${idx}"${ui.diagDfbetasColIdx === idx ? ' selected' : ''}>${esc(lbl)}</option>`
                  )
                  .join('')}
              </select>
            `
                : ''
            }
          </div>
        </div>

        <div class="flex items-center gap-2 flex-wrap text-xs">
          <span class="glass-pill">n = ${esc(diag.n)} · rank = ${esc(diag.rank)} · df<sub>res</sub> = ${esc(diag.df_res)}</span>
          <span class="glass-pill">t<sub>95%</sub> = ±${esc(formatNum(th.t_limit_95, 2))}</span>
          <span class="glass-pill">t<sub>Bonf</sub> = ±${esc(formatNum(th.t_limit_bonferroni, 2))}</span>
          <span class="glass-pill">Lev 2p/n = ${esc(formatNum(th.leverage_limit, 3))}</span>
          <span class="glass-pill">Cook's = ${esc(formatNum(th.cooks_limit, 2))}</span>
          <span class="glass-pill">DFFITS = ±${esc(formatNum(th.dffits_limit, 2))}</span>
        </div>
      `;
      out.appendChild(ctrl);

      // Plots Area
      const plotsArea = document.createElement('div');
      let plotIds = [];
      if (ui.diagViewMode === 'single') {
        plotsArea.className = 'flex-col gap-4';
        plotIds = [ui.diagSinglePlot];
      } else {
        plotsArea.className = 'chart-grid-2';
        if (ui.diagGridGroup === 'core') {
          plotIds = ['normal', 'res_pred', 'res_run', 'pred_act'];
        } else if (ui.diagGridGroup === 'influence') {
          plotIds = ['box_cox', 'res_factor', 'cooks', 'leverage'];
        } else {
          plotIds = DIAG_PLOT_LIST.map((p) => p.id);
        }
      }

      for (const pid of plotIds) {
        const meta = DIAG_PLOT_LIST.find((p) => p.id === pid);
        const titleTxt = meta?.key ? t(meta.key) : biText(meta?.labelEn || pid, meta?.labelTh || pid);
        const frame = document.createElement('div');
        frame.className = 'chart-frame';
        frame.innerHTML = `
          <div class="chart-header">
            <div class="chart-title-group">
              <h4 class="chart-title">${esc(titleTxt)}</h4>
            </div>
            ${
              ui.diagViewMode === 'grid2x2'
                ? `<button type="button" class="glass-btn glass-btn-sm" data-enlarge="${esc(pid)}">⤢</button>`
                : ''
            }
          </div>
          <div class="chart-svg-host" style="flex-direction: column;" data-diag-host></div>
        `;
        frame.querySelector('[data-enlarge]')?.addEventListener('click', () => {
          ui.diagViewMode = 'single';
          ui.diagSinglePlot = pid;
          renderDiagContent(diag);
        });
        plotsArea.appendChild(frame);
        renderSingleDiagnosticChart(frame.querySelector('[data-diag-host]'), diag, pid, {
          enlarged: ui.diagViewMode === 'single',
        });
      }
      out.appendChild(plotsArea);

      // Diagnostics Report Table
      const tblSurface = document.createElement('div');
      tblSurface.className = 'scientific-surface';
      tblSurface.innerHTML = `
        <div class="scientific-surface-header">
          <h3 class="scientific-surface-title">
            <span>${esc(t('diag.reportTable'))}</span>
            <span class="glass-badge badge-neutral">${rows.length} ${esc(biText('active runs', 'แถวที่วิเคราะห์'))}</span>
          </h3>
          <button type="button" class="glass-btn glass-btn-sm" data-copy-diag>${esc(t('anova.copyTable'))}</button>
        </div>
        <div class="stat-table-wrap" style="max-height: 440px; overflow-y: auto;">
          <table class="stat-table" data-tbl-diag>
            <thead>
              <tr>
                <th class="num">${esc(t('sheet.runOrder'))}</th>
                <th class="num">${esc(t('sheet.stdOrder'))}</th>
                <th class="num">${esc(t('diag.actual'))}</th>
                <th class="num">${esc(t('diag.predicted'))}</th>
                <th class="num">${esc(t('diag.residual'))}</th>
                <th class="num">${esc(t('diag.leverageCol'))}</th>
                <th class="num">${esc(t('diag.intStud'))}</th>
                <th class="num">${esc(t('diag.extStud'))}</th>
                <th class="num">${esc(t('diag.cooksCol'))}</th>
                <th class="num">${esc(t('diag.dffitsCol'))}</th>
                <th>${esc(t('diag.flags'))}</th>
              </tr>
            </thead>
            <tbody>
              ${rows
                .map((r) => {
                  const flags = [];
                  if (r.is_outlier_t) flags.push('<span class="glass-badge badge-critical">Outlier |t|</span>');
                  else if (r.is_warning_t_95) flags.push('<span class="glass-badge badge-warn">|t| &gt; 95%</span>');
                  if (r.is_high_leverage) flags.push('<span class="glass-badge badge-violet">High Lev</span>');
                  if (r.is_influential_cook) flags.push(`<span class="glass-badge badge-critical">Cook's D</span>`);
                  if (r.is_influential_dffits) flags.push('<span class="glass-badge badge-warn">DFFITS</span>');

                  const isCrit = r.is_outlier_t || r.is_influential_cook;
                  const isWarn = !isCrit && (r.is_warning_t_95 || r.is_high_leverage || r.is_influential_dffits);
                  const rowCls = isCrit ? 'row-lof-sig' : isWarn ? 'row-aliased' : '';

                  return `
                    <tr class="${rowCls}">
                      <td class="num" style="font-weight: 600;">${esc(r.run_order)}</td>
                      <td class="num text-muted">${esc(r.std_order)}</td>
                      <td class="num">${esc(formatNum(r.actual_raw, 4))}</td>
                      <td class="num">${esc(formatNum(r.predicted_raw, 4))}</td>
                      <td class="num">${esc(formatNum(r.residual, 4))}</td>
                      <td class="num">${esc(formatNum(r.leverage, 4))}</td>
                      <td class="num">${esc(formatNum(r.internally_studentized, 3))}</td>
                      <td class="num" style="font-weight: ${r.is_outlier_t ? 700 : 400};">${esc(
                        formatNum(r.externally_studentized, 3)
                      )}</td>
                      <td class="num">${esc(formatNum(r.cooks_distance, 4))}</td>
                      <td class="num">${esc(formatNum(r.dffits, 3))}</td>
                      <td>
                        <div class="flex items-center gap-1 flex-wrap">
                          ${flags.length ? flags.join('') : '<span class="text-muted">—</span>'}
                        </div>
                      </td>
                    </tr>
                  `;
                })
                .join('')}
            </tbody>
          </table>
        </div>
      `;
      tblSurface.querySelector('[data-copy-diag]')?.addEventListener('click', async () => {
        try {
          await copyTableHtml(tblSurface.querySelector('[data-tbl-diag]'));
          ctx?.toast?.(t('anova.copied'), 'good');
        } catch (err) {
          ctx?.toast?.(String(err.message || err), 'error');
        }
      });
      out.appendChild(tblSurface);

      // Wire Diagnostic Controls
      ctrl.querySelectorAll('[data-mode]').forEach((b) => {
        b.addEventListener('click', () => {
          ui.diagViewMode = b.dataset.mode;
          renderDiagContent(diag);
        });
      });
      ctrl.querySelectorAll('[data-group]').forEach((b) => {
        b.addEventListener('click', () => {
          ui.diagGridGroup = b.dataset.group;
          renderDiagContent(diag);
        });
      });
      ctrl.querySelector('[data-diag-single]')?.addEventListener('change', (e) => {
        ui.diagSinglePlot = e.target.value;
        renderDiagContent(diag);
      });
      ctrl.querySelector('[data-diag-factor]')?.addEventListener('change', (e) => {
        ui.diagFactorIdx = parseInt(e.target.value, 10);
        if (ui.diagViewMode === 'single') ui.diagSinglePlot = 'res_factor';
        else if (ui.diagGridGroup === 'core') ui.diagGridGroup = 'influence';
        renderDiagContent(diag);
      });
      ctrl.querySelectorAll('[data-inf]').forEach((b) => {
        b.addEventListener('click', () => {
          ui.diagInfluenceKind = b.dataset.inf;
          if (ui.diagViewMode === 'single') ui.diagSinglePlot = 'dffits_dfbetas';
          else if (ui.diagGridGroup !== 'all9') ui.diagGridGroup = 'all9';
          renderDiagContent(diag);
        });
      });
      ctrl.querySelector('[data-diag-dfbetas-col]')?.addEventListener('change', (e) => {
        ui.diagDfbetasColIdx = parseInt(e.target.value, 10);
        if (ui.diagViewMode === 'single') ui.diagSinglePlot = 'dffits_dfbetas';
        renderDiagContent(diag);
      });

      tabBody.appendChild(out);
    };

    if (ui.diagReport) {
      renderDiagContent(ui.diagReport);
      return;
    }

    api
      .computeDiagnostics({ table: design, config: cfg })
      .then((rep) => {
        if (destroyed || seq !== tabReqSeq) return;
        ui.diagReport = rep;
        renderDiagContent(rep);
      })
      .catch((err) => {
        if (destroyed || seq !== tabReqSeq) return;
        setTabStatus('');
        tabBody.innerHTML = `
          <div class="alert-critical">
            <span class="alert-icon">⚠</span>
            <div class="alert-content">
              <div class="alert-title">${esc(biText('Diagnostics Error', 'ไม่สามารถคำนวณค่า Diagnostics ได้'))}</div>
              <div class="alert-body">${esc(String(err?.message || err))}</div>
            </div>
          </div>
        `;
      });
  }

  // =========================================================================
  // TAB 7 — MODEL GRAPHS (1F, INTERACTION, PERTURBATION, CUBE, CONTOUR, 3D)
  // =========================================================================

  let graphCanvasHostEl = null;
  let graphControlsEl = null;

  function ensureValidGraphAxisIndices() {
    const factors = design.factors || [];
    const numIdx = getNumericFactorIndices(design);
    const n = factors.length;

    if (n > 0) {
      if (ui.graphOneFactorIdx < 0 || ui.graphOneFactorIdx >= n) ui.graphOneFactorIdx = 0;
    }
    if (n >= 2) {
      if (ui.graphInterX < 0 || ui.graphInterX >= n) ui.graphInterX = 0;
      if (ui.graphInterTrace < 0 || ui.graphInterTrace >= n || ui.graphInterTrace === ui.graphInterX) {
        ui.graphInterTrace = ui.graphInterX === 0 ? 1 : 0;
      }
    }
    if (numIdx.length >= 2) {
      if (!numIdx.includes(ui.graphFactorX)) ui.graphFactorX = numIdx[0];
      if (!numIdx.includes(ui.graphFactorY) || ui.graphFactorY === ui.graphFactorX) {
        ui.graphFactorY = numIdx.find((i) => i !== ui.graphFactorX) ?? numIdx[1];
      }
    }
    if (n >= 3) {
      const picked = new Set();
      if (ui.graphCubeX < 0 || ui.graphCubeX >= n) ui.graphCubeX = 0;
      picked.add(ui.graphCubeX);
      if (ui.graphCubeY < 0 || ui.graphCubeY >= n || picked.has(ui.graphCubeY)) {
        ui.graphCubeY = Array.from({ length: n }, (_, i) => i).find((i) => !picked.has(i)) ?? 1;
      }
      picked.add(ui.graphCubeY);
      if (ui.graphCubeZ < 0 || ui.graphCubeZ >= n || picked.has(ui.graphCubeZ)) {
        ui.graphCubeZ = Array.from({ length: n }, (_, i) => i).find((i) => !picked.has(i)) ?? 2;
      }
    }
  }

  function renderModelGraphsTab() {
    ensureValidGraphAxisIndices();

    const GRAPH_SUBTABS = [
      { id: 'one_factor', key: 'graphs.oneFactor' },
      { id: 'interaction', key: 'graphs.interaction' },
      { id: 'perturbation', key: 'graphs.perturbation' },
      { id: 'cube', key: 'graphs.cube' },
      { id: 'contour', key: 'graphs.contour' },
      { id: 'surface3d', key: 'graphs.surface3d' },
    ];

    const wrap = document.createElement('div');
    wrap.className = 'flex-col gap-4';

    // Sub-tabs bar
    const subNav = document.createElement('div');
    subNav.className = 'flex items-center justify-between flex-wrap gap-2';
    subNav.innerHTML = `
      <div class="glass-tabs" data-graph-subtabs>
        ${GRAPH_SUBTABS.map(
          (g) => `
          <button type="button" class="glass-tab${ui.graphSubTab === g.id ? ' active' : ''}" data-gsub="${g.id}">
            <span>${esc(t(g.key))}</span>
          </button>
        `
        ).join('')}
      </div>
      <span class="glass-pill text-xs">
        ${esc(biText('Live Factors Tool Sync Active', 'เชื่อมโยงแถบปรับปัจจัยแบบเรียลไทม์'))}
      </span>
    `;
    wrap.appendChild(subNav);

    // Dynamic Contextual Controls Bar
    graphControlsEl = document.createElement('div');
    graphControlsEl.className = 'glass-panel p-3';
    wrap.appendChild(graphControlsEl);

    // Chart Display Frame
    const frame = document.createElement('div');
    frame.className = 'chart-frame';
    frame.innerHTML = `
      <div class="chart-header">
        <div class="chart-title-group">
          <h3 class="chart-title" data-gframe-title>${esc(t('graphs.title'))}</h3>
          <span class="chart-subtitle" data-gframe-sub>${esc(respTitle)}</span>
        </div>
        <div class="chart-toolbar" data-gframe-actions></div>
      </div>
      <div data-gframe-host></div>
    `;
    wrap.appendChild(frame);

    graphCanvasHostEl = frame.querySelector('[data-gframe-host]');
    const frameTitleEl = frame.querySelector('[data-gframe-title]');
    const frameSubEl = frame.querySelector('[data-gframe-sub]');
    const frameActionsEl = frame.querySelector('[data-gframe-actions]');

    tabBody.appendChild(wrap);

    function renderGraphControlsBar() {
      const factors = design.factors || [];
      const numIdx = getNumericFactorIndices(design);
      const sub = ui.graphSubTab;
      ensureValidGraphAxisIndices();

      if (sub === 'one_factor') {
        ctx?.setAxisRoles?.({ x: ui.graphOneFactorIdx });
      } else if (sub === 'interaction' && factors.length >= 2) {
        ctx?.setAxisRoles?.({ x: ui.graphInterX, y: ui.graphInterTrace });
      } else if (sub === 'cube' && factors.length >= 3) {
        ctx?.setAxisRoles?.({ x: ui.graphCubeX, y: ui.graphCubeY, z: ui.graphCubeZ });
      } else if ((sub === 'contour' || sub === 'surface3d') && numIdx.length >= 2) {
        ctx?.setAxisRoles?.({ x: ui.graphFactorX, y: ui.graphFactorY });
      } else {
        ctx?.setAxisRoles?.({});
      }

      const factorOptions = (indices, selectedIdx) =>
        indices
          .map((fi) => {
            const f = factors[fi];
            return `<option value="${fi}"${fi === selectedIdx ? ' selected' : ''}>${esc(`${f.id}: ${f.name}`)}</option>`;
          })
          .join('');
      const allIdx = factors.map((_, i) => i);

      let controlsHtml = '';
      if (sub === 'one_factor') {
        controlsHtml = `
          <div class="flex items-center gap-3 flex-wrap">
            <div class="flex items-center gap-2">
              <label class="form-label">${esc(t('graphs.xAxis'))}:</label>
              <select class="glass-select sm" style="width: 180px;" data-gctrl="one-x">${factorOptions(allIdx, ui.graphOneFactorIdx)}</select>
            </div>
            <span class="text-xs text-muted">${esc(biText(
              'Other factors held at current Factors Tool settings.',
              'ปัจจัยอื่นคงที่ตามค่าในแถบ Factors Tool'
            ))}</span>
          </div>
        `;
      } else if (sub === 'interaction') {
        controlsHtml = `
          <div class="flex items-center gap-3 flex-wrap">
            <div class="flex items-center gap-2">
              <label class="form-label">${esc(t('graphs.xAxis'))}:</label>
              <select class="glass-select sm" style="width: 170px;" data-gctrl="inter-x">${factorOptions(allIdx, ui.graphInterX)}</select>
            </div>
            <div class="flex items-center gap-2">
              <label class="form-label">${esc(t('graphs.traceFactor'))}:</label>
              <select class="glass-select sm" style="width: 170px;" data-gctrl="inter-trace">${factorOptions(allIdx, ui.graphInterTrace)}</select>
            </div>
          </div>
        `;
      } else if (sub === 'perturbation') {
        const hv = getHeldValues(ctx, design);
        const refSummary = factors
          .map((f, i) => `${f.id}=${typeof hv[i] === 'number' ? formatNum(hv[i], 3, { trimZeros: true }) : hv[i]}`)
          .join(' · ');
        controlsHtml = `
          <div class="flex items-center justify-between flex-wrap gap-2">
            <span class="text-xs text-muted">${esc(biText('Reference Point (from Factors Tool):', 'จุดอ้างอิง (จากแถบ Factors Tool):'))}</span>
            <span class="glass-badge badge-primary mono">${esc(refSummary)}</span>
          </div>
        `;
      } else if (sub === 'cube') {
        controlsHtml = `
          <div class="flex items-center gap-3 flex-wrap">
            <div class="flex items-center gap-2">
              <label class="form-label">${esc(t('graphs.xAxis'))}:</label>
              <select class="glass-select sm" style="width: 155px;" data-gctrl="cube-x">${factorOptions(allIdx, ui.graphCubeX)}</select>
            </div>
            <div class="flex items-center gap-2">
              <label class="form-label">${esc(t('graphs.yAxis'))}:</label>
              <select class="glass-select sm" style="width: 155px;" data-gctrl="cube-y">${factorOptions(allIdx, ui.graphCubeY)}</select>
            </div>
            <div class="flex items-center gap-2">
              <label class="form-label">${esc(t('graphs.zAxis'))}:</label>
              <select class="glass-select sm" style="width: 155px;" data-gctrl="cube-z">${factorOptions(allIdx, ui.graphCubeZ)}</select>
            </div>
          </div>
        `;
      } else if (sub === 'contour' || sub === 'surface3d') {
        controlsHtml = `
          <div class="flex items-center justify-between flex-wrap gap-3">
            <div class="flex items-center gap-3 flex-wrap">
              ${
                numIdx.length >= 2
                  ? `
                <div class="flex items-center gap-2">
                  <label class="form-label">${esc(t('graphs.xAxis'))}:</label>
                  <select class="glass-select sm" style="width: 155px;" data-gctrl="surf-x">${factorOptions(numIdx, ui.graphFactorX)}</select>
                </div>
                <div class="flex items-center gap-2">
                  <label class="form-label">${esc(t('graphs.yAxis'))}:</label>
                  <select class="glass-select sm" style="width: 155px;" data-gctrl="surf-y">${factorOptions(numIdx, ui.graphFactorY)}</select>
                </div>
              `
                  : ''
              }
              <div class="flex items-center gap-2">
                <label class="form-label">${esc(t('graphs.colormap'))}:</label>
                <select class="glass-select sm" style="width: 138px;" data-gctrl="cmap">
                  ${COLORMAP_OPTIONS.map(
                    (c) => `<option value="${c.value}"${ui.colormap === c.value ? ' selected' : ''}>${esc(t(c.labelKey))}</option>`
                  ).join('')}
                </select>
              </div>
            </div>

            ${
              sub === 'surface3d'
                ? `
              <div class="flex items-center gap-3 flex-wrap">
                <label class="flex items-center gap-1 text-xs" style="cursor: pointer; color: var(--text-secondary);">
                  <input type="checkbox" data-gctrl="floor" ${ui.showFloorContours ? 'checked' : ''} />
                  <span>${esc(t('graphs.showFloor'))}</span>
                </label>
                <label class="flex items-center gap-1 text-xs" style="cursor: pointer; color: var(--text-secondary);">
                  <input type="checkbox" data-gctrl="wire" ${ui.showWireframe ? 'checked' : ''} />
                  <span>${esc(t('graphs.showWireframe'))}</span>
                </label>
                <label class="flex items-center gap-1 text-xs" style="cursor: pointer; color: var(--text-secondary);">
                  <input type="checkbox" data-gctrl="pts" ${ui.showDesignPoints ? 'checked' : ''} />
                  <span>${esc(t('graphs.showPoints'))}</span>
                </label>
              </div>
            `
                : `
              <span class="text-xs text-muted">${esc(t('graphs.clickFlagHint'))}</span>
            `
            }
          </div>
        `;
      }

      graphControlsEl.innerHTML = controlsHtml;

      // Wire contextual control handlers
      graphControlsEl.querySelector('[data-gctrl="one-x"]')?.addEventListener('change', (e) => {
        ui.graphOneFactorIdx = parseInt(e.target.value, 10);
        fetchAndRenderGraph(false);
      });

      const interXSel = graphControlsEl.querySelector('[data-gctrl="inter-x"]');
      const interTSel = graphControlsEl.querySelector('[data-gctrl="inter-trace"]');
      interXSel?.addEventListener('change', (e) => {
        const nx = parseInt(e.target.value, 10);
        if (nx === ui.graphInterTrace) {
          ui.graphInterTrace = ui.graphInterX;
          if (interTSel) interTSel.value = String(ui.graphInterTrace);
        }
        ui.graphInterX = nx;
        fetchAndRenderGraph(false);
      });
      interTSel?.addEventListener('change', (e) => {
        const nt = parseInt(e.target.value, 10);
        if (nt === ui.graphInterX) {
          ui.graphInterX = ui.graphInterTrace;
          if (interXSel) interXSel.value = String(ui.graphInterX);
        }
        ui.graphInterTrace = nt;
        fetchAndRenderGraph(false);
      });

      const cubeX = graphControlsEl.querySelector('[data-gctrl="cube-x"]');
      const cubeY = graphControlsEl.querySelector('[data-gctrl="cube-y"]');
      const cubeZ = graphControlsEl.querySelector('[data-gctrl="cube-z"]');
      const handleCubeSwap = (which, nextVal) => {
        const prev = which === 'x' ? ui.graphCubeX : which === 'y' ? ui.graphCubeY : ui.graphCubeZ;
        if (which !== 'x' && nextVal === ui.graphCubeX) ui.graphCubeX = prev;
        if (which !== 'y' && nextVal === ui.graphCubeY) ui.graphCubeY = prev;
        if (which !== 'z' && nextVal === ui.graphCubeZ) ui.graphCubeZ = prev;
        if (which === 'x') ui.graphCubeX = nextVal;
        if (which === 'y') ui.graphCubeY = nextVal;
        if (which === 'z') ui.graphCubeZ = nextVal;
        if (cubeX) cubeX.value = String(ui.graphCubeX);
        if (cubeY) cubeY.value = String(ui.graphCubeY);
        if (cubeZ) cubeZ.value = String(ui.graphCubeZ);
        fetchAndRenderGraph(false);
      };
      cubeX?.addEventListener('change', (e) => handleCubeSwap('x', parseInt(e.target.value, 10)));
      cubeY?.addEventListener('change', (e) => handleCubeSwap('y', parseInt(e.target.value, 10)));
      cubeZ?.addEventListener('change', (e) => handleCubeSwap('z', parseInt(e.target.value, 10)));

      const surfX = graphControlsEl.querySelector('[data-gctrl="surf-x"]');
      const surfY = graphControlsEl.querySelector('[data-gctrl="surf-y"]');
      surfX?.addEventListener('change', (e) => {
        const nx = parseInt(e.target.value, 10);
        if (nx === ui.graphFactorY) {
          ui.graphFactorY = ui.graphFactorX;
          if (surfY) surfY.value = String(ui.graphFactorY);
        }
        ui.graphFactorX = nx;
        ui.contourFlags = [];
        fetchAndRenderGraph(false);
      });
      surfY?.addEventListener('change', (e) => {
        const ny = parseInt(e.target.value, 10);
        if (ny === ui.graphFactorX) {
          ui.graphFactorX = ui.graphFactorY;
          if (surfX) surfX.value = String(ui.graphFactorX);
        }
        ui.graphFactorY = ny;
        ui.contourFlags = [];
        fetchAndRenderGraph(false);
      });

      graphControlsEl.querySelector('[data-gctrl="cmap"]')?.addEventListener('change', (e) => {
        ui.colormap = e.target.value;
        if (ui.graphSubTab === 'surface3d' && surface3d) {
          surface3d.setColormap(ui.colormap);
        } else if (ui.graphSubTab === 'contour' && lastGraphData) {
          paintGraphResult(lastGraphData, false);
        }
      });

      graphControlsEl.querySelector('[data-gctrl="floor"]')?.addEventListener('change', (e) => {
        ui.showFloorContours = e.target.checked;
        surface3d?.setOptions({ showFloorContours: ui.showFloorContours });
      });
      graphControlsEl.querySelector('[data-gctrl="wire"]')?.addEventListener('change', (e) => {
        ui.showWireframe = e.target.checked;
        surface3d?.setOptions({ showWireframe: ui.showWireframe });
      });
      graphControlsEl.querySelector('[data-gctrl="pts"]')?.addEventListener('change', (e) => {
        ui.showDesignPoints = e.target.checked;
        surface3d?.setOptions({ showDesignPoints: ui.showDesignPoints });
      });
    }

    function configure3dHeaderActions() {
      const presets = [
        ['isometric', t('graphs.viewIso')],
        ['top', t('graphs.viewTop')],
        ['front', t('graphs.viewFront')],
        ['side', t('graphs.viewSide')],
      ];
      frameActionsEl.innerHTML = `
        <div class="glass-segmented" data-3d-presets>
          ${presets
            .map(
              ([k, lbl]) =>
                `<button type="button" class="glass-segmented-btn${ui.active3dPreset === k ? ' active' : ''}" data-preset="${k}">${esc(
                  lbl
                )}</button>`
            )
            .join('')}
        </div>
        <button type="button" class="glass-btn glass-btn-sm" data-reset-cam>${esc(t('graphs.resetCamera'))}</button>
        <button type="button" class="glass-btn glass-btn-sm" data-export-dpi="300">${esc(t('export.png300'))}</button>
        <button type="button" class="glass-btn glass-btn-sm" data-export-dpi="600">${esc(t('export.png600'))}</button>
      `;
      frameActionsEl.querySelectorAll('[data-preset]').forEach((btn) => {
        btn.addEventListener('click', () => {
          const p = btn.dataset.preset;
          ui.active3dPreset = p;
          surface3d?.setView(p, true);
          frameActionsEl.querySelectorAll('[data-preset]').forEach((b) => {
            b.classList.toggle('active', b.dataset.preset === p);
          });
        });
      });
      frameActionsEl.querySelector('[data-reset-cam]')?.addEventListener('click', () => {
        ui.active3dPreset = 'isometric';
        surface3d?.resetCamera(true);
        frameActionsEl.querySelectorAll('[data-preset]').forEach((b) => {
          b.classList.toggle('active', b.dataset.preset === 'isometric');
        });
      });
      frameActionsEl.querySelectorAll('[data-export-dpi]').forEach((btn) => {
        btn.addEventListener('click', () => {
          const dpi = Number(btn.dataset.exportDpi) || 300;
          surface3d?.exportPng(`${stem}_3d_surface_${dpi}dpi.png`, dpi);
        });
      });
    }

    function paintGraphResult(data, inPlaceUpdate) {
      if (destroyed || !graphCanvasHostEl) return;
      const sub = ui.graphSubTab;
      const theme = getTheme(ctx);
      lastGraphData = data;

      if (sub === 'surface3d') {
        const pairKey = `${data.factor_x_index}:${data.factor_y_index}`;
        if (frameTitleEl) {
          frameTitleEl.textContent = `${t('graphs.surface3d')}: ${data.response_name || respDef.name}`;
        }
        if (frameSubEl) {
          frameSubEl.textContent = `${data.factor_x_id}: ${data.factor_x_name} × ${data.factor_y_id}: ${data.factor_y_name} · ${formatNum(
            data.z_min,
            3
          )} – ${formatNum(data.z_max, 3)}`;
        }

        if (inPlaceUpdate && surface3d && surface3dPairKey === pairKey && surface3dHostEl === graphCanvasHostEl) {
          // Smoothly update WebGL2 mesh IN-PLACE without resetting camera angle!
          surface3d.update(data, {
            colormap: ui.colormap,
            showFloorContours: ui.showFloorContours,
            showWireframe: ui.showWireframe,
            showDesignPoints: ui.showDesignPoints,
            theme,
          });
          return;
        }

        destroySurface3d();
        configure3dHeaderActions();
        graphCanvasHostEl.className = 'chart-3d-host';
        graphCanvasHostEl.style.height = '510px';
        surface3d = createSurface3D(graphCanvasHostEl, data, {
          colormap: ui.colormap,
          showFloorContours: ui.showFloorContours,
          showWireframe: ui.showWireframe,
          showDesignPoints: ui.showDesignPoints,
          showToolbar: false,
          theme,
        });
        surface3dHostEl = graphCanvasHostEl;
        surface3dPairKey = pairKey;
        return;
      }

      // 2D SVG Graph Modes
      destroySurface3d();
      frameActionsEl.innerHTML = '';
      graphCanvasHostEl.className = 'chart-svg-host';
      graphCanvasHostEl.style.height = '';
      graphCanvasHostEl.style.flexDirection = 'column';

      let svg = null;
      let baseName = `${stem}_${sub}`;

      if (sub === 'one_factor') {
        if (frameTitleEl) frameTitleEl.textContent = `${t('graphs.oneFactor')}: ${respDef.name} vs ${data.factor_name}`;
        if (frameSubEl) frameSubEl.textContent = `${data.factor_id}: ${data.factor_name}${data.factor_units ? ` (${data.factor_units})` : ''}`;
        svg = renderOneFactorPlot(graphCanvasHostEl, data, { theme, width: 760, height: 460 });
        baseName = `${stem}_one_factor_${sanitizeStem(data.factor_id || data.factor_name)}`;
      } else if (sub === 'interaction') {
        if (frameTitleEl) frameTitleEl.textContent = `${t('graphs.interaction')}: ${data.factor_x_id} × ${data.factor_trace_id}`;
        if (frameSubEl) frameSubEl.textContent = `${data.factor_x_name} × ${data.factor_trace_name}`;
        svg = renderInteractionPlot(graphCanvasHostEl, data, { theme, width: 780, height: 460 });
        baseName = `${stem}_interaction_${sanitizeStem(data.factor_x_id)}_${sanitizeStem(data.factor_trace_id)}`;
      } else if (sub === 'perturbation') {
        if (frameTitleEl) frameTitleEl.textContent = `${t('graphs.perturbation')} — ${respDef.name}`;
        if (frameSubEl) frameSubEl.textContent = `Ref Predicted: ${formatNum(data.ref_predicted, 4)}`;
        svg = renderPerturbationPlot(graphCanvasHostEl, data, { theme, width: 780, height: 460 });
        baseName = `${stem}_perturbation`;
      } else if (sub === 'cube') {
        if (frameTitleEl) frameTitleEl.textContent = `${t('graphs.cube')} — ${respDef.name}`;
        if (frameSubEl) frameSubEl.textContent = (data.factor_names || []).join(' × ');
        svg = renderCubePlot(graphCanvasHostEl, data, { theme, width: 720, height: 480 });
        baseName = `${stem}_cube`;
      } else if (sub === 'contour') {
        if (frameTitleEl) frameTitleEl.textContent = `${t('graphs.contour')}: ${data.response_name || respDef.name}`;
        if (frameSubEl) {
          frameSubEl.textContent = `${data.factor_x_id}: ${data.factor_x_name} × ${data.factor_y_id}: ${data.factor_y_name}`;
        }
        svg = renderContourPlot(graphCanvasHostEl, data, {
          theme,
          colormap: ui.colormap,
          width: 760,
          height: 510,
          flags: ui.contourFlags,
          onClickPoint: (x, y, z) => {
            ui.contourFlags = [{ x, y, z }];
          },
        });
        baseName = `${stem}_contour_${sanitizeStem(data.factor_x_id)}_${sanitizeStem(data.factor_y_id)}`;
        if (svg) {
          attachChartToolbar(graphCanvasHostEl, svg, baseName, [
            {
              label: t('graphs.clearFlags'),
              title: t('graphs.clearFlags'),
              onClick: () => {
                ui.contourFlags = [];
                paintGraphResult(data, false);
              },
            },
          ]);
          return;
        }
      }

      if (svg) {
        attachChartToolbar(graphCanvasHostEl, svg, baseName);
      }
    }

    const graphRunner = createLatestRunner(async (inPlaceUpdate, signal) => {
      if (destroyed || signal?.aborted || activeTab !== 'model_graphs') return;
      const sub = ui.graphSubTab;
      const seq = ++graphReqSeq;

      if (!inPlaceUpdate) {
        setTabStatus(`<span class="glass-pill"><span class="loading-spinner"></span> ${esc(t('common.loading'))}</span>`);
      }

      const cfg = getConfig();
      const held = getHeldValues(ctx, design);

      let payload;
      if (sub === 'one_factor') {
        payload = {
          table: design,
          config: cfg,
          graph_type: 'OneFactor',
          factor_x: ui.graphOneFactorIdx,
          held_values: held,
          resolution: 41,
          alpha: cfg.alpha,
        };
      } else if (sub === 'interaction') {
        payload = {
          table: design,
          config: cfg,
          graph_type: 'Interaction',
          factor_x: ui.graphInterX,
          factor_y: ui.graphInterTrace,
          factor_trace: ui.graphInterTrace,
          held_values: held,
          resolution: 35,
          alpha: cfg.alpha,
        };
      } else if (sub === 'perturbation') {
        payload = {
          table: design,
          config: cfg,
          graph_type: 'Perturbation',
          held_values: held,
          resolution: 41,
          alpha: cfg.alpha,
        };
      } else if (sub === 'cube') {
        payload = {
          table: design,
          config: cfg,
          graph_type: 'Cube',
          factor_x: ui.graphCubeX,
          factor_y: ui.graphCubeY,
          factor_z: ui.graphCubeZ,
          held_values: held,
          alpha: cfg.alpha,
        };
      } else {
        payload = {
          table: design,
          config: cfg,
          graph_type: 'Surface',
          factor_x: ui.graphFactorX,
          factor_y: ui.graphFactorY,
          held_values: held,
          resolution: sub === 'surface3d' ? 37 : 41,
          alpha: cfg.alpha,
        };
      }

      try {
        const res = await api.modelGraphs(payload, { signal });
        if (destroyed || signal?.aborted || seq !== graphReqSeq || activeTab !== 'model_graphs') return;
        setTabStatus('');
        if (sub === 'perturbation') renderGraphControlsBar();
        paintGraphResult(res, inPlaceUpdate);
      } catch (err) {
        if (isAbortError(err) || signal?.aborted || destroyed || seq !== graphReqSeq || activeTab !== 'model_graphs') {
          return;
        }
        setTabStatus('');
        destroySurface3d();
        graphCanvasHostEl.className = 'chart-svg-host';
        graphCanvasHostEl.style.height = '';
        graphCanvasHostEl.innerHTML = `
          <div class="alert-critical" style="margin: 16px;">
            <span class="alert-icon">⚠</span>
            <div class="alert-content">
              <div class="alert-title">${esc(biText('Graph Generation Failed', 'ไม่สามารถสร้างกราฟได้'))}</div>
              <div class="alert-body">${esc(String(err?.message || err))}</div>
            </div>
          </div>
        `;
      }
    });
    activeGraphRunner = graphRunner;

    function fetchAndRenderGraph(inPlaceUpdate = false) {
      if (destroyed) return;
      const sub = ui.graphSubTab;
      const numIdx = getNumericFactorIndices(design);
      const factors = design.factors || [];

      if (sub === 'one_factor') {
        ctx?.setAxisRoles?.({ x: ui.graphOneFactorIdx });
      } else if (sub === 'interaction' && factors.length >= 2) {
        ctx?.setAxisRoles?.({ x: ui.graphInterX, y: ui.graphInterTrace });
      } else if (sub === 'cube' && factors.length >= 3) {
        ctx?.setAxisRoles?.({ x: ui.graphCubeX, y: ui.graphCubeY, z: ui.graphCubeZ });
      } else if ((sub === 'contour' || sub === 'surface3d') && numIdx.length >= 2) {
        ctx?.setAxisRoles?.({ x: ui.graphFactorX, y: ui.graphFactorY });
      } else {
        ctx?.setAxisRoles?.({});
      }

      // Client-side feasibility checks for clean UX messaging
      if ((sub === 'contour' || sub === 'surface3d') && numIdx.length < 2) {
        graphRunner.cancel();
        destroySurface3d();
        frameActionsEl.innerHTML = '';
        graphCanvasHostEl.className = 'chart-svg-host';
        graphCanvasHostEl.style.height = '';
        graphCanvasHostEl.innerHTML = `
          <div class="empty-state">
            <h4 class="empty-state-title">${esc(biText('2 Numeric Factors Required', 'ต้องมีปัจจัยชนิดตัวเลขอย่างน้อย 2 ปัจจัย'))}</h4>
            <p>${esc(biText(
              '2D Contour and 3D Surface plots require at least 2 numeric factors. Try One Factor or Interaction plots instead.',
              'กราฟ Contour 2 มิติ และพื้นผิว 3 มิติต้องใช้ปัจจัยตัวเลขอย่างน้อย 2 ปัจจัย ลองใช้กราฟ One Factor หรือ Interaction แทน'
            ))}</p>
          </div>
        `;
        return;
      }
      if (sub === 'interaction' && factors.length < 2) {
        graphRunner.cancel();
        destroySurface3d();
        frameActionsEl.innerHTML = '';
        graphCanvasHostEl.className = 'chart-svg-host';
        graphCanvasHostEl.innerHTML = `
          <div class="empty-state">
            <h4 class="empty-state-title">${esc(biText('2 Factors Required', 'ต้องมีอย่างน้อย 2 ปัจจัย'))}</h4>
            <p>${esc(biText('Interaction plots require at least 2 factors.', 'กราฟ Interaction ต้องใช้ปัจจัยอย่างน้อย 2 ปัจจัย'))}</p>
          </div>
        `;
        return;
      }
      if (sub === 'cube' && factors.length < 3) {
        graphRunner.cancel();
        destroySurface3d();
        frameActionsEl.innerHTML = '';
        graphCanvasHostEl.className = 'chart-svg-host';
        graphCanvasHostEl.innerHTML = `
          <div class="empty-state">
            <h4 class="empty-state-title">${esc(biText('3 Factors Required', 'ต้องมีอย่างน้อย 3 ปัจจัย'))}</h4>
            <p>${esc(biText('Cube plots require at least 3 factors.', 'กราฟลูกบาศก์ (Cube Plot) ต้องใช้ปัจจัยอย่างน้อย 3 ปัจจัย'))}</p>
          </div>
        `;
        return;
      }
      if (sub === 'perturbation' && numIdx.length < 1) {
        graphRunner.cancel();
        destroySurface3d();
        frameActionsEl.innerHTML = '';
        graphCanvasHostEl.className = 'chart-svg-host';
        graphCanvasHostEl.innerHTML = `
          <div class="empty-state">
            <h4 class="empty-state-title">${esc(biText('Numeric Factor Required', 'ต้องมีปัจจัยชนิดตัวเลขอย่างน้อย 1 ปัจจัย'))}</h4>
            <p>${esc(biText('Perturbation plots require at least 1 numeric factor.', 'กราฟ Perturbation ต้องใช้ปัจจัยตัวเลขอย่างน้อย 1 ปัจจัย'))}</p>
          </div>
        `;
        return;
      }

      graphRunner(inPlaceUpdate);
    }

    // Wire sub-tab switching
    subNav.querySelectorAll('[data-gsub]').forEach((btn) => {
      btn.addEventListener('click', () => {
        const nextSub = btn.dataset.gsub;
        if (nextSub === ui.graphSubTab) return;
        ui.graphSubTab = nextSub;
        subNav.querySelectorAll('[data-gsub]').forEach((b) => {
          b.classList.toggle('active', b.dataset.gsub === ui.graphSubTab);
        });
        renderGraphControlsBar();
        fetchAndRenderGraph(false);
      });
    });

    // Expose live refresh handler for Factors Tool subscription
    liveModelGraphRefresh = () => {
      if (destroyed || activeTab !== 'model_graphs') return;
      fetchAndRenderGraph(true);
    };

    renderGraphControlsBar();
    fetchAndRenderGraph(false);
  }

  // -------------------------------------------------------------------------
  // Real-Time Factors Tool Subscription (coalesced + AbortSignal) & Theme Listener
  // -------------------------------------------------------------------------

  const unsubHeld =
    typeof ctx?.onHeldValuesChange === 'function'
      ? ctx.onHeldValuesChange(() => {
          if (destroyed || activeTab !== 'model_graphs') return;
          if (heldDebounceTimer) clearTimeout(heldDebounceTimer);
          heldDebounceTimer = setTimeout(() => {
            heldDebounceTimer = null;
            if (!destroyed && activeTab === 'model_graphs' && typeof liveModelGraphRefresh === 'function') {
              liveModelGraphRefresh();
            }
          }, 40);
        })
      : null;

  const onThemeChange = (evt) => {
    if (destroyed) return;
    const nextTheme = evt?.detail?.theme || getTheme(ctx);
    if (activeTab === 'model_graphs' && ui.graphSubTab === 'surface3d' && surface3d) {
      surface3d.setTheme(nextTheme);
    } else if (
      activeTab === 'transform' ||
      activeTab === 'model' ||
      activeTab === 'anova' ||
      activeTab === 'diagnostics' ||
      activeTab === 'model_graphs'
    ) {
      renderActiveTab();
    }
  };
  window.addEventListener('luminadoe:theme-change', onThemeChange);

  // Initial mount
  updateStepperChrome();
  renderActiveTab();

  // Teardown cleanup function returned to shell
  return function cleanupAnalysis() {
    destroyed = true;
    liveModelGraphRefresh = null;
    cancelModelGraphRunner();
    activeGraphRunner = null;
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

export default renderAnalysis;

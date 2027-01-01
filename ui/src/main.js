/**
 * LuminaDOE — Real-Optical Liquid Glass Desktop Shell & Application Controller
 * Pure ES2022, zero external dependencies.
 *
 * Orchestrates:
 *   - Real-Optical Liquid Glass Engine (Snell bevel refraction + Fresnel sheen)
 *   - Unified shared application state & `ctx` contract for all views
 *   - Top Glass Ribbon (New Design, Samples, Import, Export, Glass/Theme/Lang, Health)
 *   - Left Navigation Tree (Design, Evaluation, Analysis per-response, Optimization, Post Analysis)
 *   - Center Main Stage (with automatic view teardown & WebGL2 cleanup)
 *   - Right Factors Tool Dock (always synced, collapsible)
 *   - Bottom Status Bar (design stats, glass mode, Rust engine latency)
 *   - Keyboard shortcuts (Ctrl+S -> .doex, Ctrl+Shift+D -> Light/Dark, Escape -> close modals)
 */

import api, {
  downloadText,
  downloadBase64,
  fileToText,
  fileToBase64,
  getTransportMode,
  isLoadedSample,
  isTauri,
  takeLaunchFile,
} from './api.js';
import {
  initOpticalGlass,
  setTheme as applyOpticalTheme,
  getTheme,
  setGlassMode as applyOpticalGlassMode,
  getGlassMode,
} from './glass/optical.js';
import { t, getLang, setLang as applyI18nLang, formatNum } from './i18n.js';

import { renderFactorsTool } from './views/factorsTool.js';
import { renderAnalysis } from './views/analysis.js';

const VIEW_MODULE_MAP = {
  wizard: { path: './views/wizard.js', exportName: 'renderWizard' },
  summary: { path: './views/sheet.js', exportName: 'renderSummary' },
  sheet: { path: './views/sheet.js', exportName: 'renderSheet' },
  notes: { path: './views/sheet.js', exportName: 'renderNotes' },
  evaluation: { path: './views/evaluation.js', exportName: 'renderEvaluation' },
  numerical: { path: './views/optimization.js', exportName: 'renderNumericalOpt' },
  graphical: { path: './views/optimization.js', exportName: 'renderGraphicalOpt' },
  pointPrediction: { path: './views/postanalysis.js', exportName: 'renderPointPrediction' },
  confirmation: { path: './views/postanalysis.js', exportName: 'renderConfirmation' },
};

const loadedViewModules = new Map();
const pendingViewModules = new Map();

function loadViewModule(path) {
  if (loadedViewModules.has(path)) {
    return Promise.resolve(loadedViewModules.get(path));
  }
  if (!pendingViewModules.has(path)) {
    const p = import(path)
      .then((mod) => {
        loadedViewModules.set(path, mod);
        pendingViewModules.delete(path);
        return mod;
      })
      .catch((err) => {
        pendingViewModules.delete(path);
        throw err;
      });
    pendingViewModules.set(path, p);
  }
  return pendingViewModules.get(path);
}

/* ==========================================================================
   Utilities & Factor/Term Defaults
   ========================================================================== */

function escapeHtml(str) {
  return String(str ?? '')
    .replace(/&/g, '&amp;')
    .replace(/</g, '&lt;')
    .replace(/>/g, '&gt;')
    .replace(/"/g, '&quot;');
}

function isNumericFactor(f) {
  if (!f) return false;
  if (f.type === 'Numeric') return true;
  if (f.type === 'Categoric') return false;
  if (f.kind && 'Numeric' in f.kind) return true;
  return Number.isFinite(Number(f.low)) && Number.isFinite(Number(f.high));
}

function defaultHeldValues(table) {
  return (table?.factors || []).map((f) => {
    if (isNumericFactor(f)) {
      const low = Number(f.low ?? f.kind?.Numeric?.low ?? -1);
      const high = Number(f.high ?? f.kind?.Numeric?.high ?? 1);
      return Number.isFinite(low) && Number.isFinite(high) ? 0.5 * (low + high) : 0;
    }
    const levels = f.levels ?? f.kind?.Categoric?.levels ?? [];
    return levels[0] ?? '';
  });
}

function reconcileHeldValues(table, prevHeld) {
  const defaults = defaultHeldValues(table);
  if (!Array.isArray(prevHeld) || prevHeld.length === 0) return defaults;
  return (table?.factors || []).map((f, idx) => {
    const prev = prevHeld[idx];
    if (isNumericFactor(f)) {
      const n = Number(prev);
      return Number.isFinite(n) ? n : defaults[idx];
    }
    const levels = f.levels ?? f.kind?.Categoric?.levels ?? [];
    if (typeof prev === 'string' && levels.includes(prev)) return prev;
    return defaults[idx];
  });
}

function generateLocalTerms(factors, order) {
  const k = (factors || []).length;
  const terms = [];
  if (order === 'Mean' || k === 0) return terms;
  // Main effects
  for (let i = 0; i < k; i++) {
    terms.push([[i, 1]]);
  }
  if (order === 'Linear') return terms;
  // 2-factor interactions
  for (let i = 0; i < k; i++) {
    for (let j = i + 1; j < k; j++) {
      terms.push([
        [i, 1],
        [j, 1],
      ]);
    }
  }
  if (order === '2FI') return terms;
  // Pure quadratic terms (numeric factors only)
  for (let i = 0; i < k; i++) {
    if (isNumericFactor(factors[i])) {
      terms.push([[i, 2]]);
    }
  }
  return terms;
}

function detectSuggestedDefaultOrder(table) {
  const kind = String(table?.kind || 'HistoricalData');
  const factors = table?.factors || [];
  const k = factors.length;
  const numCount = factors.filter(isNumericFactor).length;
  const activeRuns = (table?.rows || []).filter((r) => !r.ignored).length;

  if (kind === 'CentralComposite' || kind === 'BoxBehnken') {
    return numCount > 0 ? 'Quadratic' : '2FI';
  }
  if (kind === 'DefinitiveScreening' || kind === 'DOptimal') {
    const nQuad = 1 + k + (k * (k - 1)) / 2 + numCount;
    if (numCount > 0 && activeRuns >= nQuad) return 'Quadratic';
    if (kind === 'DOptimal') {
      const n2fi = 1 + k + (k * (k - 1)) / 2;
      if (k >= 2 && activeRuns >= n2fi) return '2FI';
    }
    return 'Linear';
  }
  if (kind === 'PlackettBurman') {
    return 'Linear';
  }
  if (kind === 'TwoLevelFactorial') {
    const n2fi = 1 + k + (k * (k - 1)) / 2;
    return k >= 2 && activeRuns >= n2fi ? '2FI' : 'Linear';
  }
  if (kind === 'FractionalFactorial') {
    const n2fi = 1 + k + (k * (k - 1)) / 2;
    return k >= 2 && k <= 4 && activeRuns > n2fi ? '2FI' : 'Linear';
  }
  if (kind === 'GeneralFactorial') {
    return k >= 2 && activeRuns >= 8 ? '2FI' : 'Linear';
  }
  // HistoricalData fallback before async fitSummary refinement
  const nQuad = 1 + k + (k * (k - 1)) / 2 + numCount;
  if (numCount >= 1 && activeRuns > nQuad + 1) return 'Quadratic';
  const n2fi = 1 + k + (k * (k - 1)) / 2;
  if (k >= 2 && activeRuns > n2fi) return '2FI';
  return 'Linear';
}

function shouldIncludeCurvature(table) {
  const kind = String(table?.kind || '');
  if (kind !== 'TwoLevelFactorial' && kind !== 'FractionalFactorial') return false;
  const hasCenter = (table?.rows || []).some((r) => !r.ignored && r.point_type === 'Center');
  const hasNumeric = (table?.factors || []).some(isNumericFactor);
  return hasCenter && hasNumeric;
}

function normalizeAnalysisConfig(cfg, respIdx, fallbackTerms, table) {
  const base = cfg && typeof cfg === 'object' ? cfg : {};
  return {
    response_index: respIdx,
    transform: base.transform && typeof base.transform === 'object' ? { ...base.transform } : { type: 'None' },
    terms: Array.isArray(base.terms) ? base.terms : fallbackTerms,
    include_blocks: base.include_blocks !== undefined ? Boolean(base.include_blocks) : true,
    include_curvature:
      base.include_curvature !== undefined
        ? Boolean(base.include_curvature)
        : shouldIncludeCurvature(table),
    ss_type: base.ss_type || 'TypeIII',
    alpha: Number.isFinite(Number(base.alpha)) && Number(base.alpha) > 0 && Number(base.alpha) < 1
      ? Number(base.alpha)
      : 0.05,
  };
}

function normalizeNodeId(nodeId) {
  const map = {
    'point-prediction': 'pointPrediction',
    point_prediction: 'pointPrediction',
    overlay: 'graphical',
    graphical_opt: 'graphical',
    numerical_opt: 'numerical',
    design_sheet: 'sheet',
    'design-sheet': 'sheet',
  };
  return map[nodeId] || nodeId || 'sheet';
}

function normalizeOrderName(raw) {
  const s = String(raw || '').toLowerCase();
  if (s === 'mean') return 'Mean';
  if (s === 'linear') return 'Linear';
  if (s === '2fi' || s === 'twofi' || s === 'two_fi') return '2FI';
  if (s === 'quadratic') return 'Quadratic';
  if (s === 'cubic') return 'Cubic';
  return null;
}

function getActiveRunStats(design) {
  if (!design) return { total: 0, active: 0, ignored: 0 };
  const rows = design.rows || [];
  let ignored = 0;
  for (const r of rows) if (r.ignored) ignored++;
  return { total: rows.length, active: rows.length - ignored, ignored };
}

/* ==========================================================================
   Application State & Lifecycle Tracking
   ========================================================================== */

const state = {
  design: null,
  analyses: [],
  anovaCache: {},
  heldValues: [],
  lastOptSolutions: [],
  activeNode: 'analysis',
  activeResponseIdx: 0,
  activeAnalysisTab: 'anova',
  theme: 'light',
  glassMode: 'optical',
  lang: getLang(),
  health: null,
  samples: [],
  navCollapsed: false,
  dockCollapsed: false,
  activeAxisRoles: {},
  activeAxes: null,
  lastLatencyMs: null,
  designVersion: 0,
};

const stageHeldListeners = new Set();
const dockHeldListeners = new Set();

let currentStageCleanup = null;
let currentDockCleanup = null;
let activePopover = null;
let activeModalClose = null;

// Shell DOM references (mounted once by mountShell())
const dom = {
  app: null,
  workspace: null,
  projectNameEl: null,
  ribbonSamplesBtn: null,
  ribbonExportBtn: null,
  ribbonImportInput: null,
  ribbonHealthPill: null,
  ribbonGlassSeg: null,
  ribbonThemeBtn: null,
  ribbonLangSeg: null,
  ribbonDockToggleBtn: null,
  ribbonNavToggleBtn: null,
  navScroll: null,
  stageBody: null,
  factorsDock: null,
  statusLeft: null,
  statusRight: null,
  toastContainer: null,
  modalRoot: null,
};

/* ==========================================================================
   Toast & Modal Helpers
   ========================================================================== */

function toast(msg, kind = 'info') {
  const host = dom.toastContainer || document.getElementById('toast-container');
  if (!host) return;
  const kindClass =
    kind === 'good' || kind === 'success'
      ? 'toast-good'
      : kind === 'warn' || kind === 'warning'
        ? 'toast-warn'
        : kind === 'error' || kind === 'critical'
          ? 'toast-error'
          : 'toast-info';
  const icon =
    kindClass === 'toast-good'
      ? '✓'
      : kindClass === 'toast-warn'
        ? '⚠'
        : kindClass === 'toast-error'
          ? '✖'
          : 'ℹ';

  const el = document.createElement('div');
  el.className = `toast ${kindClass}`;
  el.setAttribute('role', 'status');
  el.innerHTML = `
    <span style="font-weight:700;flex-shrink:0;">${icon}</span>
    <span style="flex:1;min-width:0;word-break:break-word;">${escapeHtml(msg)}</span>
  `;
  el.style.cursor = 'pointer';

  const dismiss = () => {
    if (!el.isConnected) return;
    el.style.opacity = '0';
    el.style.transform = 'translateX(14px)';
    el.style.transition = 'opacity 160ms ease, transform 160ms ease';
    setTimeout(() => el.remove(), 170);
  };
  el.addEventListener('click', dismiss);
  host.appendChild(el);
  setTimeout(dismiss, kindClass === 'toast-error' ? 5600 : 3800);
}

function closePopover() {
  if (activePopover) {
    activePopover.remove();
    activePopover = null;
  }
}

function openPopover(anchorEl, contentEl) {
  closePopover();
  const pop = document.createElement('div');
  pop.className = 'glass-popover';
  pop.style.cssText =
    'position:fixed;z-index:var(--z-popover);min-width:240px;max-width:380px;max-height:70vh;overflow-y:auto;padding:6px;';
  pop.appendChild(contentEl);
  document.body.appendChild(pop);

  const rect = anchorEl.getBoundingClientRect();
  const popRect = pop.getBoundingClientRect();
  let left = rect.left;
  if (left + popRect.width > window.innerWidth - 12) {
    left = Math.max(12, window.innerWidth - popRect.width - 12);
  }
  const top = Math.min(window.innerHeight - popRect.height - 12, rect.bottom + 6);
  pop.style.left = `${left}px`;
  pop.style.top = `${Math.max(8, top)}px`;

  activePopover = pop;
  return pop;
}

function closeModal() {
  if (typeof activeModalClose === 'function') {
    const fn = activeModalClose;
    activeModalClose = null;
    fn();
  }
  const root = dom.modalRoot || document.getElementById('modal-root');
  if (root) root.innerHTML = '';
}

function openModal({ title, bodyEl, footerEl, size = '' }) {
  closeModal();
  const root = dom.modalRoot || document.getElementById('modal-root');
  if (!root) return () => {};

  const overlay = document.createElement('div');
  overlay.className = 'modal-overlay';
  const sizeClass = size === 'lg' ? 'modal-lg' : size === 'sm' ? 'modal-sm' : '';

  overlay.innerHTML = `
    <div class="glass-modal modal-dialog ${sizeClass}" role="dialog" aria-modal="true">
      <div class="modal-header">
        <h2 class="modal-title">${escapeHtml(title)}</h2>
        <button type="button" class="glass-btn glass-btn-ghost glass-btn-icon glass-btn-sm" data-modal-close aria-label="${escapeHtml(t('common.close'))}">✕</button>
      </div>
      <div class="modal-body"></div>
      ${footerEl ? '<div class="modal-footer"></div>' : ''}
    </div>
  `;

  overlay.querySelector('.modal-body').appendChild(bodyEl);
  if (footerEl) {
    overlay.querySelector('.modal-footer').appendChild(footerEl);
  }

  const doClose = () => {
    overlay.remove();
    activeModalClose = null;
  };
  overlay.addEventListener('click', (ev) => {
    if (ev.target === overlay || ev.target.closest('[data-modal-close]')) {
      doClose();
    }
  });

  root.appendChild(overlay);
  activeModalClose = doClose;
  return doClose;
}

/* ==========================================================================
   Auto-Save Draft & Recovery (`localStorage`)
   ========================================================================== */

const AUTOSAVE_STORAGE_KEY = 'luminadoe.autosave.v1';
const AUTOSAVE_MAX_CHARS = 512 * 1024;
const AUTOSAVE_DEBOUNCE_MS = 600;
let autosaveTimer = null;

function writeAutosaveDraftNow() {
  if (!state.design || typeof state.design !== 'object') return false;
  if (typeof window === 'undefined' || !window.localStorage) return false;
  try {
    const payload = {
      version: 1,
      savedAt: Date.now(),
      design: state.design,
      analyses: Array.isArray(state.analyses) ? state.analyses : [],
      activeNode: state.activeNode,
      activeResponseIdx: state.activeResponseIdx,
    };
    const json = JSON.stringify(payload);
    if (json.length > AUTOSAVE_MAX_CHARS) {
      return false;
    }
    window.localStorage.setItem(AUTOSAVE_STORAGE_KEY, json);
    return true;
  } catch {
    return false;
  }
}

function scheduleAutosaveDraft() {
  if (autosaveTimer) clearTimeout(autosaveTimer);
  autosaveTimer = setTimeout(() => {
    autosaveTimer = null;
    writeAutosaveDraftNow();
  }, AUTOSAVE_DEBOUNCE_MS);
}

function flushAutosaveDraft() {
  if (!autosaveTimer) return;
  clearTimeout(autosaveTimer);
  autosaveTimer = null;
  writeAutosaveDraftNow();
}

function clearAutosaveDraft() {
  if (autosaveTimer) {
    clearTimeout(autosaveTimer);
    autosaveTimer = null;
  }
  try {
    window.localStorage?.removeItem(AUTOSAVE_STORAGE_KEY);
  } catch {
    // ignore storage errors
  }
}

function readAutosaveDraft() {
  try {
    const raw = window.localStorage?.getItem(AUTOSAVE_STORAGE_KEY);
    if (!raw || raw.length > AUTOSAVE_MAX_CHARS) return null;
    const parsed = JSON.parse(raw);
    if (!parsed || typeof parsed !== 'object' || parsed.version !== 1) return null;
    const d = parsed.design;
    if (!d || typeof d !== 'object') return null;
    if (!Array.isArray(d.factors) || !Array.isArray(d.rows)) return null;
    const analyses = Array.isArray(parsed.analyses) ? parsed.analyses : null;
    return {
      version: 1,
      savedAt: Number.isFinite(Number(parsed.savedAt)) ? Number(parsed.savedAt) : null,
      design: d,
      analyses,
      activeNode: typeof parsed.activeNode === 'string' ? parsed.activeNode : null,
      activeResponseIdx: Number.isInteger(parsed.activeResponseIdx) ? parsed.activeResponseIdx : 0,
    };
  } catch {
    return null;
  }
}

/* ==========================================================================
   Shared App Context (`ctx`) Implementation
   ========================================================================== */

function recordLatency(ms) {
  if (Number.isFinite(ms)) {
    state.lastLatencyMs = ms;
    renderStatusBar();
  }
}

function getAnalysisConfig(respIdx) {
  const idx = Math.max(0, Number(respIdx) || 0);
  const design = state.design;
  if (!design) return null;
  if (!state.analyses[idx]) {
    const order = detectSuggestedDefaultOrder(design);
    const terms = generateLocalTerms(design.factors, order);
    state.analyses[idx] = normalizeAnalysisConfig(null, idx, terms, design);
  }
  return state.analyses[idx];
}

function setAnalysisConfig(respIdx, cfg) {
  const idx = Math.max(0, Number(respIdx) || 0);
  const design = state.design;
  if (!design) return;
  const fallbackTerms = generateLocalTerms(design.factors, detectSuggestedDefaultOrder(design));
  state.analyses[idx] = normalizeAnalysisConfig(cfg, idx, fallbackTerms, design);
  delete state.anovaCache[idx];
  renderNavTree();
  scheduleAutosaveDraft();
}

async function setDesign(table, optionalAnalyses = null) {
  if (!table || typeof table !== 'object') return;

  state.designVersion += 1;
  const myVersion = state.designVersion;

  state.design = table;
  state.heldValues = defaultHeldValues(table);
  state.anovaCache = {};
  state.lastOptSolutions = [];
  state.activeAxisRoles = {};
  state.activeAxes = null;
  state.activeResponseIdx = 0;
  state.activeAnalysisTab = 'anova';

  const responses = table.responses || [];

  // Synchronously seed valid AnalysisConfigs so any immediate view render works without null gaps
  const defaultOrder = detectSuggestedDefaultOrder(table);
  const syncTerms = generateLocalTerms(table.factors || [], defaultOrder);
  const optList = Array.isArray(optionalAnalyses) ? optionalAnalyses : [];

  state.analyses = responses.map((_, rIdx) => {
    const matched = optList.find((c) => c && Number(c.response_index) === rIdx) || optList[rIdx] || null;
    return normalizeAnalysisConfig(matched, rIdx, syncTerms, table);
  });

  // Immediately refresh chrome & Factors Tool Dock
  renderProjectTitle();
  renderNavTree();
  renderDock();
  renderStatusBar();

  // Local `generateLocalTerms` matches Rust `coding::generate_terms_for_order` identically
  // for Mean / Linear / 2FI / Quadratic. Only round-trip to Rust for Cubic or HistoricalData
  // (where `fitSummary` refines the suggested model order per response).
  const needsBackendTerms =
    optList.length === 0 &&
    (table.factors || []).length > 0 &&
    responses.length > 0 &&
    (defaultOrder === 'Cubic' || table.kind === 'HistoricalData');

  if (needsBackendTerms) {
    try {
      if (defaultOrder === 'Cubic') {
        const t0 = performance.now();
        const gen = await api.generateTerms(table.factors, defaultOrder);
        recordLatency(performance.now() - t0);
        if (state.designVersion !== myVersion) return;

        const rustTerms = Array.isArray(gen?.terms) ? gen.terms : syncTerms;
        state.analyses = responses.map((_, rIdx) =>
          normalizeAnalysisConfig(
            { ...state.analyses[rIdx], terms: rustTerms },
            rIdx,
            rustTerms,
            table
          )
        );
      }

      // For HistoricalData with measurements, optionally refine each response via api.fitSummary
      if (table.kind === 'HistoricalData') {
        const summaries = await Promise.allSettled(
          responses.map((_, rIdx) =>
            api.fitSummary({
              table,
              response_index: rIdx,
              transform: { type: 'None' },
              include_blocks: true,
            })
          )
        );
        if (state.designVersion !== myVersion) return;

        for (let rIdx = 0; rIdx < summaries.length; rIdx++) {
          const item = summaries[rIdx];
          if (item.status !== 'fulfilled') continue;
          const sug = normalizeOrderName(item.value?.suggested_order);
          if (sug && sug !== defaultOrder) {
            if (sug !== 'Cubic') {
              const refinedTerms = generateLocalTerms(table.factors || [], sug);
              state.analyses[rIdx] = normalizeAnalysisConfig(
                { ...state.analyses[rIdx], terms: refinedTerms },
                rIdx,
                refinedTerms,
                table
              );
            } else {
              try {
                const g2 = await api.generateTerms(table.factors, sug);
                if (state.designVersion !== myVersion) return;
                if (Array.isArray(g2?.terms)) {
                  state.analyses[rIdx] = normalizeAnalysisConfig(
                    { ...state.analyses[rIdx], terms: g2.terms },
                    rIdx,
                    g2.terms,
                    table
                  );
                }
              } catch {
                // keep default terms
              }
            }
          }
        }
      }
    } catch {
      // Keep synchronously constructed terms if backend is temporarily unreachable
    }
  }
}

function updateDesign(mutatorFn) {
  if (!state.design || typeof mutatorFn !== 'function') return;
  const maybeNext = mutatorFn(state.design);
  if (maybeNext && typeof maybeNext === 'object') {
    state.design = maybeNext;
  }

  state.heldValues = reconcileHeldValues(state.design, state.heldValues);
  state.anovaCache = {};
  state.lastOptSolutions = [];

  const responses = state.design.responses || [];
  const defaultOrder = detectSuggestedDefaultOrder(state.design);
  const fallbackTerms = generateLocalTerms(state.design.factors || [], defaultOrder);

  state.analyses = responses.map((_, rIdx) =>
    normalizeAnalysisConfig(state.analyses[rIdx], rIdx, fallbackTerms, state.design)
  );
  if (state.activeResponseIdx >= responses.length) {
    state.activeResponseIdx = Math.max(0, responses.length - 1);
  }

  renderProjectTitle();
  renderNavTree();
  renderDock();
  renderStatusBar();
  scheduleAutosaveDraft();
}

async function setUserDesign(table, optionalAnalyses = null) {
  await setDesign(table, optionalAnalyses);
  if (isLoadedSample(table)) {
    clearAutosaveDraft();
  } else {
    scheduleAutosaveDraft();
  }
}

function setHeldValues(vals) {
  if (!Array.isArray(vals)) return;
  state.heldValues = [...vals];

  for (const fn of stageHeldListeners) {
    try {
      fn(state.heldValues);
    } catch (err) {
      console.error('[main] stage heldValues listener error:', err);
    }
  }
  for (const fn of dockHeldListeners) {
    try {
      fn(state.heldValues);
    } catch (err) {
      console.error('[main] dock heldValues listener error:', err);
    }
  }

  // Fallback sync if factorsTool did not attach its own listener and user isn't actively dragging inside dock
  if (dockHeldListeners.size === 0 && dom.factorsDock) {
    const activeInDock = dom.factorsDock.contains(document.activeElement);
    if (!activeInDock) {
      renderDock();
    }
  }
}

function setLastOptSolutions(sols) {
  state.lastOptSolutions = Array.isArray(sols) ? sols : [];
  renderNavTree();
  window.dispatchEvent(
    new CustomEvent('luminadoe:opt-solutions', { detail: { solutions: state.lastOptSolutions } })
  );
  if (dom.factorsDock && !dom.factorsDock.contains(document.activeElement) && dockHeldListeners.size === 0) {
    renderDock();
  }
}

function setAxisRoles(roles) {
  state.activeAxisRoles = roles && typeof roles === 'object' ? { ...roles } : {};
  let axes = null;
  if (roles && typeof roles === 'object') {
    const next = {};
    if (roles.x !== undefined) next.x = roles.x;
    if (roles.y !== undefined) next.y = roles.y;
    if (roles.z !== undefined) next.z = roles.z;
    for (const [k, v] of Object.entries(roles)) {
      const idx = Number(k);
      if (!Number.isInteger(idx)) continue;
      if (v === 'X') next.x = idx;
      else if (v === 'Y') next.y = idx;
      else if (v === 'Z') next.z = idx;
    }
    if (Object.keys(next).length > 0) axes = next;
  }
  state.activeAxes = axes;
  window.dispatchEvent(new CustomEvent('luminadoe:axes-change', { detail: { axes } }));
}

let stageRenderSeq = 0;

function teardownStageView() {
  stageRenderSeq += 1;
  if (typeof currentStageCleanup === 'function') {
    try {
      currentStageCleanup();
    } catch (err) {
      console.error('[main] view cleanup error:', err);
    }
    currentStageCleanup = null;
  }
  stageHeldListeners.clear();
  state.activeAxisRoles = {};
  state.activeAxes = null;
  window.dispatchEvent(new CustomEvent('luminadoe:axes-change', { detail: { axes: null } }));
}

function createStageCtx() {
  return {
    state,
    setDesign: setUserDesign,
    updateDesign,
    getAnalysisConfig,
    setAnalysisConfig,
    setHeldValues,
    onHeldValuesChange(fn) {
      if (typeof fn !== 'function') return () => {};
      stageHeldListeners.add(fn);
      return () => stageHeldListeners.delete(fn);
    },
    setLastOptSolutions,
    setAxisRoles,
    navigate,
    toast,
    refreshAll,
    recordLatency,
  };
}

function createDockCtx() {
  return {
    state,
    setDesign: setUserDesign,
    updateDesign,
    getAnalysisConfig,
    setAnalysisConfig,
    setHeldValues,
    onHeldValuesChange(fn) {
      if (typeof fn !== 'function') return () => {};
      dockHeldListeners.add(fn);
      return () => dockHeldListeners.delete(fn);
    },
    setLastOptSolutions,
    setAxisRoles,
    navigate,
    toast,
    refreshAll,
    recordLatency,
  };
}

function navigate(nodeId, opts = {}) {
  const normalized = normalizeNodeId(nodeId);
  state.activeNode = normalized;

  if (opts && typeof opts === 'object') {
    if (opts.responseIdx !== undefined && opts.responseIdx !== null) {
      const rIdx = Number(opts.responseIdx);
      const maxR = Math.max(0, (state.design?.responses?.length || 1) - 1);
      if (Number.isFinite(rIdx)) {
        state.activeResponseIdx = Math.max(0, Math.min(maxR, rIdx));
      }
    }
    if (typeof opts.analysisTab === 'string') {
      state.activeAnalysisTab = opts.analysisTab;
    } else if (typeof opts.tab === 'string') {
      state.activeAnalysisTab = opts.tab;
    }
  }

  closePopover();
  renderNavTree();
  renderActiveStage();
  renderStatusBar();
}

function renderStageError(nodeName, err) {
  console.error('[main] failed to render view:', nodeName, err);
  if (!dom.stageBody) return;
  dom.stageBody.innerHTML = `
    <div class="stage-content">
      <div class="alert-critical">
        <span class="alert-icon">✖</span>
        <div class="alert-content">
          <div class="alert-title">View Render Error (${escapeHtml(nodeName)})</div>
          <div class="alert-body">${escapeHtml(err?.message || String(err))}</div>
        </div>
      </div>
    </div>
  `;
}

function renderActiveStage() {
  if (!dom.stageBody) return;
  teardownStageView();
  const mySeq = stageRenderSeq;
  const activeNode = state.activeNode;
  dom.stageBody.innerHTML = '';
  dom.stageBody.scrollTop = 0;

  const ctx = createStageCtx();

  const mountWithFn = (renderFn) => {
    try {
      const cleanup = renderFn(dom.stageBody, ctx);
      if (typeof cleanup === 'function') {
        currentStageCleanup = cleanup;
      }
    } catch (err) {
      renderStageError(activeNode, err);
    }
  };

  if (activeNode === 'analysis') {
    mountWithFn(renderAnalysis);
    return;
  }

  const entry = VIEW_MODULE_MAP[activeNode] || VIEW_MODULE_MAP.sheet;
  const cachedMod = loadedViewModules.get(entry.path);
  if (cachedMod && typeof cachedMod[entry.exportName] === 'function') {
    mountWithFn(cachedMod[entry.exportName]);
    return;
  }

  loadViewModule(entry.path)
    .then((mod) => {
      if (mySeq !== stageRenderSeq || !dom.stageBody) return;
      const fn = mod?.[entry.exportName];
      if (typeof fn !== 'function') {
        throw new Error(`Missing view export "${entry.exportName}" in ${entry.path}`);
      }
      mountWithFn(fn);
    })
    .catch((err) => {
      if (mySeq !== stageRenderSeq || !dom.stageBody) return;
      renderStageError(activeNode, err);
    });
}

function renderDock() {
  if (!dom.factorsDock) return;
  if (typeof currentDockCleanup === 'function') {
    try {
      currentDockCleanup();
    } catch {
      // ignore
    }
    currentDockCleanup = null;
  }
  dockHeldListeners.clear();
  dom.factorsDock.innerHTML = '';

  try {
    const cleanup = renderFactorsTool(dom.factorsDock, createDockCtx());
    if (typeof cleanup === 'function') {
      currentDockCleanup = cleanup;
    }
  } catch (err) {
    console.error('[main] failed to render Factors Tool dock:', err);
  }
}

function refreshAll() {
  renderRibbonLabels();
  renderProjectTitle();
  renderHealthPill();
  renderNavTree();
  renderDock();
  renderActiveStage();
  renderStatusBar();
}

/* ==========================================================================
   Import & Export Pipelines (Top Ribbon)
   ========================================================================== */

function getAllAnalysesForExport() {
  if (!state.design) return [];
  return (state.design.responses || []).map((_, rIdx) => getAnalysisConfig(rIdx)).filter(Boolean);
}

async function handleExport(format) {
  if (!state.design) {
    toast(t('app.noDesign'), 'warn');
    return;
  }
  closePopover();

  const analyses = getAllAnalysesForExport();
  const lang = state.lang || 'en';
  const t0 = performance.now();

  try {
    if (format === 'xlsx' || format === 'docx') {
      const out = await api.exportBinaryBase64({
        format,
        table: state.design,
        analyses,
        lang,
      });
      recordLatency(performance.now() - t0);
      const res = await downloadBase64(out.filename, out.base64, out.mime);
      if (res && res.cancelled) return;
      toast(res?.path && isTauri() ? `Saved: ${res.path}` : `Exported ${out.filename}`, 'good');
      return;
    }

    const out = await api.exportText({
      format,
      table: state.design,
      analyses,
      lang,
    });
    recordLatency(performance.now() - t0);

    if (format === 'html_report') {
      const res = await downloadText(out.filename, out.content, out.mime);
      if (res && res.cancelled) return;
      if (!isTauri()) {
        try {
          const blob = new Blob([out.content], { type: 'text/html;charset=utf-8' });
          const url = URL.createObjectURL(blob);
          window.open(url, '_blank', 'noopener');
          setTimeout(() => URL.revokeObjectURL(url), 60000);
        } catch {
          // Download already triggered above
        }
      }
      toast(
        res?.path && isTauri()
          ? `Saved report: ${res.path}`
          : `Generated printable report ${out.filename}`,
        'good'
      );
      return;
    }

    const res = await downloadText(out.filename, out.content, out.mime);
    if (res && res.cancelled) return;
    toast(res?.path && isTauri() ? `Saved: ${res.path}` : `Exported ${out.filename}`, 'good');
  } catch (err) {
    toast(err?.message || `Export (${format}) failed`, 'error');
  }
}

/* ==========================================================================
   Publication Report Builder & Offscreen High-DPI Chart Rasterizer (v0.2.0)
   ========================================================================== */

const REPORT_META_STORAGE_KEY = 'luminadoe.reportMeta.v1';

function readReportMeta() {
  try {
    const raw = window.localStorage?.getItem(REPORT_META_STORAGE_KEY);
    if (!raw) return { author: '', organization: '' };
    const parsed = JSON.parse(raw);
    return {
      author: typeof parsed?.author === 'string' ? parsed.author : '',
      organization: typeof parsed?.organization === 'string' ? parsed.organization : '',
    };
  } catch {
    return { author: '', organization: '' };
  }
}

function writeReportMeta(author, organization) {
  try {
    window.localStorage?.setItem(
      REPORT_META_STORAGE_KEY,
      JSON.stringify({
        author: String(author || '').trim(),
        organization: String(organization || '').trim(),
      })
    );
  } catch {
    // Ignore storage quota/privacy mode errors
  }
}

function pickReportResidual(row, useExternal) {
  if (useExternal && Number.isFinite(row?.externally_studentized)) {
    return row.externally_studentized;
  }
  if (Number.isFinite(row?.internally_studentized)) {
    return row.internally_studentized;
  }
  return row?.residual;
}

/**
 * Rasterizes an SVG element onto a crisp solid-white `#ffffff` offscreen canvas
 * at `scale`× resolution and returns a `data:image/png;base64,...` Data URL.
 */
async function svgElementToPngBase64(svgEl, scale = 2) {
  if (!svgEl) return null;

  const clone = svgEl.cloneNode(true);
  let vbX = 0;
  let vbY = 0;
  let width = Number(clone.getAttribute('data-svg2d-width')) || Number(clone.getAttribute('width')) || 720;
  let height = Number(clone.getAttribute('data-svg2d-height')) || Number(clone.getAttribute('height')) || 480;

  const vbAttr = clone.getAttribute('viewBox');
  if (vbAttr) {
    const parts = vbAttr.trim().split(/[\s,]+/).map(Number);
    if (parts.length === 4 && parts.every((v) => Number.isFinite(v))) {
      [vbX, vbY, width, height] = parts;
    }
  }
  if (!Number.isFinite(width) || width <= 0) width = 720;
  if (!Number.isFinite(height) || height <= 0) height = 480;

  clone.setAttribute('xmlns', 'http://www.w3.org/2000/svg');
  clone.setAttribute('xmlns:xlink', 'http://www.w3.org/1999/xlink');
  clone.setAttribute('width', String(width));
  clone.setAttribute('height', String(height));
  clone.setAttribute('viewBox', `${vbX} ${vbY} ${width} ${height}`);
  clone.removeAttribute('style');
  clone.removeAttribute('data-svg2d-theme');

  clone.querySelectorAll('[data-export-ignore="true"]').forEach((n) => n.remove());
  clone.querySelectorAll('[data-pub-fill],[data-pub-stroke],[data-pub-opacity]').forEach((node) => {
    const pf = node.getAttribute('data-pub-fill');
    const ps = node.getAttribute('data-pub-stroke');
    const po = node.getAttribute('data-pub-opacity');
    if (pf !== null) node.setAttribute('fill', pf);
    if (ps !== null) node.setAttribute('stroke', ps);
    if (po !== null) node.setAttribute('opacity', po);
    node.removeAttribute('data-pub-fill');
    node.removeAttribute('data-pub-stroke');
    node.removeAttribute('data-pub-opacity');
  });

  const existingBg = clone.querySelector('[data-svg2d-bg="true"]');
  if (existingBg) {
    existingBg.setAttribute('fill', '#ffffff');
    existingBg.setAttribute('x', String(vbX));
    existingBg.setAttribute('y', String(vbY));
    existingBg.setAttribute('width', String(width));
    existingBg.setAttribute('height', String(height));
    existingBg.setAttribute('rx', '0');
  } else {
    const bg = document.createElementNS('http://www.w3.org/2000/svg', 'rect');
    bg.setAttribute('x', String(vbX));
    bg.setAttribute('y', String(vbY));
    bg.setAttribute('width', String(width));
    bg.setAttribute('height', String(height));
    bg.setAttribute('fill', '#ffffff');
    const styleRef = clone.querySelector('style');
    if (styleRef?.nextSibling) clone.insertBefore(bg, styleRef.nextSibling);
    else clone.insertBefore(bg, clone.firstChild);
  }

  let svgString = new XMLSerializer().serializeToString(clone);
  if (!svgString.startsWith('<?xml')) {
    svgString = `<?xml version="1.0" encoding="UTF-8"?>\n${svgString}`;
  }

  const img = await new Promise((resolve, reject) => {
    const image = new Image();
    image.crossOrigin = 'anonymous';
    image.onload = () => resolve(image);
    image.onerror = () => {
      if (typeof Blob !== 'undefined' && typeof URL !== 'undefined') {
        const blob = new Blob([svgString], { type: 'image/svg+xml;charset=utf-8' });
        const blobUrl = URL.createObjectURL(blob);
        const retryImg = new Image();
        retryImg.onload = () => {
          URL.revokeObjectURL(blobUrl);
          resolve(retryImg);
        };
        retryImg.onerror = (err) => {
          URL.revokeObjectURL(blobUrl);
          reject(err || new Error('Failed to load SVG into image for PNG rasterization'));
        };
        retryImg.src = blobUrl;
      } else {
        reject(new Error('Failed to load SVG into image for PNG rasterization'));
      }
    };
    image.src = `data:image/svg+xml;charset=utf-8,${encodeURIComponent(svgString)}`;
  });

  const safeScale = Math.max(1, Number(scale) || 2);
  const outW = Math.max(1, Math.round(width * safeScale));
  const outH = Math.max(1, Math.round(height * safeScale));
  const canvas = document.createElement('canvas');
  canvas.width = outW;
  canvas.height = outH;

  try {
    const ctx = canvas.getContext('2d');
    if (!ctx) return null;
    ctx.fillStyle = '#ffffff';
    ctx.fillRect(0, 0, outW, outH);
    ctx.imageSmoothingEnabled = true;
    ctx.imageSmoothingQuality = 'high';
    ctx.drawImage(img, 0, 0, outW, outH);
    const dataUrl = canvas.toDataURL('image/png');
    return dataUrl && dataUrl.startsWith('data:image/png;base64,') && dataUrl.length > 100
      ? dataUrl
      : null;
  } finally {
    canvas.width = 0;
    canvas.height = 0;
  }
}

function countValidResponseMeasurements(table, respIdx) {
  let count = 0;
  for (const row of table?.rows || []) {
    if (row.ignored) continue;
    const val = row.responses?.[respIdx];
    if (val !== null && val !== undefined && Number.isFinite(Number(val))) {
      count += 1;
    }
  }
  return count;
}

/**
 * Offscreen high-DPI (2x) publication chart rasterizer for Word (.docx) & HTML reports.
 * Dynamically imports `./charts/svg2d.js` on demand so Cold Boot stays fast.
 */
async function captureReportCharts({
  table,
  analyses,
  responseIndices,
  chartSelection,
  reportLang = 'en',
  onProgress = null,
}) {
  const wantNormal = Boolean(chartSelection?.normal);
  const wantResPred = Boolean(chartSelection?.resPred);
  const wantBoxCox = Boolean(chartSelection?.boxCox);
  const wantContour = Boolean(chartSelection?.contour);

  if (!table || (!wantNormal && !wantResPred && !wantBoxCox && !wantContour)) {
    return [];
  }

  const responses = table.responses || [];
  const validIndices = (Array.isArray(responseIndices) ? responseIndices : [])
    .filter((idx) => Number.isInteger(idx) && idx >= 0 && idx < responses.length)
    .filter((idx) => countValidResponseMeasurements(table, idx) >= 2);

  if (validIndices.length === 0) return [];

  const factors = table.factors || [];
  const numericIndices = factors
    .map((f, idx) => (isNumericFactor(f) ? idx : -1))
    .filter((idx) => idx >= 0);

  const canContour = wantContour && numericIndices.length >= 2;
  let contourX = numericIndices[0] ?? 0;
  let contourY = numericIndices[1] ?? 1;
  if (canContour) {
    if (Number.isInteger(state.activeAxes?.x) && numericIndices.includes(state.activeAxes.x)) {
      contourX = state.activeAxes.x;
    }
    if (
      Number.isInteger(state.activeAxes?.y) &&
      numericIndices.includes(state.activeAxes.y) &&
      state.activeAxes.y !== contourX
    ) {
      contourY = state.activeAxes.y;
    } else {
      contourY = numericIndices.find((idx) => idx !== contourX) ?? numericIndices[1];
    }
  }

  const perRespPlanned =
    (wantNormal ? 1 : 0) + (wantResPred ? 1 : 0) + (wantBoxCox ? 1 : 0) + (canContour ? 1 : 0);
  const totalPlanned = Math.max(1, validIndices.length * perRespPlanned);
  let stepDone = 0;

  // Dynamic import so Cold Boot bundle stays fast & untouched
  const svg2d = await import('./charts/svg2d.js');
  const isTh = reportLang === 'th';
  const heldValues = reconcileHeldValues(table, state.heldValues);
  const captured = [];

  const host = document.createElement('div');
  host.setAttribute('aria-hidden', 'true');
  host.style.cssText =
    'position:fixed;left:-9999px;top:0;width:720px;height:480px;overflow:hidden;pointer-events:none;opacity:0;';
  document.body.appendChild(host);

  try {
    for (const rIdx of validIndices) {
      const respDef = responses[rIdx];
      const respName = respDef?.name || respDef?.id || `R${rIdx + 1}`;
      const respLabel = respDef?.id ? `${respDef.id}: ${respName}` : respName;
      const cfg =
        (analyses || []).find((a) => a && Number(a.response_index) === rIdx) ||
        getAnalysisConfig(rIdx);
      if (!cfg) continue;

      let diag = null;
      if (wantNormal || wantResPred || wantBoxCox) {
        try {
          diag = await api.computeDiagnostics({ table, config: cfg });
        } catch (err) {
          console.warn(`[report-builder] computeDiagnostics skipped for ${respLabel}:`, err);
        }
      }

      const rows = Array.isArray(diag?.rows) ? diag.rows : [];
      const useExt = Boolean(diag?.normal_plot_uses_external);
      const resAxisLabel = useExt
        ? 'Externally Studentized Residuals'
        : 'Internally Studentized Residuals';

      // 1. Normal Probability Plot
      if (wantNormal) {
        stepDone += 1;
        onProgress?.({
          done: stepDone,
          total: totalPlanned,
          label: isTh ? `กราฟ Normal Plot (${respLabel})` : `Normal Plot (${respLabel})`,
        });
        try {
          const outlierByRun = new Map(
            rows.map((r) => [`${r.std_order}:${r.run_order}`, Boolean(r.is_outlier_t)])
          );
          const pts = (diag?.normal_plot || []).map((p) => ({
            ...p,
            is_outlier_t: outlierByRun.get(`${p.std_order}:${p.run_order}`) || false,
          }));
          if (pts.length > 0) {
            host.innerHTML = '';
            const title = isTh
              ? `กราฟความน่าจะเป็นปกติของเศษเหลือ — ${respLabel}`
              : `Normal Probability Plot of Residuals — ${respLabel}`;
            const svg = svg2d.renderNormalPlot(
              host,
              {
                points: pts,
                title,
                subtitle: resAxisLabel,
                xLabel: resAxisLabel,
              },
              { theme: 'light', width: 720, height: 460 }
            );
            const png = await svgElementToPngBase64(svg, 2);
            if (png) {
              captured.push({
                title,
                caption: isTh
                  ? `กราฟความน่าจะเป็นปกติของเศษเหลือ (${resAxisLabel}) สำหรับผลตอบสนอง ${respLabel}`
                  : `Normal probability plot of ${resAxisLabel.toLowerCase()} for response ${respLabel}.`,
                png_base64: png,
              });
            }
          }
        } catch (err) {
          console.warn(`[report-builder] Normal Plot capture failed for ${respLabel}:`, err);
        }
      }

      // 2. Residuals vs. Predicted
      if (wantResPred) {
        stepDone += 1;
        onProgress?.({
          done: stepDone,
          total: totalPlanned,
          label: isTh ? `กราฟ Residuals vs. Predicted (${respLabel})` : `Residuals vs. Predicted (${respLabel})`,
        });
        try {
          const pts = rows
            .map((r) => ({
              x: r.predicted_transformed,
              y: pickReportResidual(r, useExt),
              run: r.run_order,
              std: r.std_order,
              isOutlier: Boolean(r.is_outlier_t),
            }))
            .filter((p) => Number.isFinite(p.x) && Number.isFinite(p.y));

          if (pts.length > 0) {
            const th = diag?.thresholds || {};
            const tLines = [
              { value: 0, label: '', color: '#64748b', dashed: false, width: 1.1, isLimit: false },
            ];
            if (Number.isFinite(th.t_limit_95)) {
              tLines.push({ value: th.t_limit_95, label: '+95%', color: '#d97706', dashed: true, isLimit: false });
              tLines.push({ value: -th.t_limit_95, label: '−95%', color: '#d97706', dashed: true, isLimit: false });
            }
            if (Number.isFinite(th.t_limit_bonferroni)) {
              tLines.push({ value: th.t_limit_bonferroni, label: '+Bonf', color: '#dc2626', dashed: false, isLimit: true });
              tLines.push({ value: -th.t_limit_bonferroni, label: '−Bonf', color: '#dc2626', dashed: false, isLimit: true });
            }

            host.innerHTML = '';
            const title = isTh
              ? `กราฟเศษเหลือเทียบค่าทำนาย — ${respLabel}`
              : `Residuals vs. Predicted — ${respLabel}`;
            const svg = svg2d.renderScatterDiagnostic(
              host,
              {
                points: pts,
                title,
                subtitle: respLabel,
                xLabel: 'Predicted',
                yLabel: resAxisLabel,
                hLines: tLines,
                colorByRun: true,
              },
              { theme: 'light', width: 720, height: 460 }
            );
            const png = await svgElementToPngBase64(svg, 2);
            if (png) {
              captured.push({
                title,
                caption: isTh
                  ? `กราฟตรวจสอบความคงที่ของความแปรปรวน (${resAxisLabel} เทียบค่าทำนาย) สำหรับ ${respLabel}`
                  : `Homoscedasticity check (${resAxisLabel.toLowerCase()} vs. predicted values) for ${respLabel}.`,
                png_base64: png,
              });
            }
          }
        } catch (err) {
          console.warn(`[report-builder] Residuals vs. Predicted capture failed for ${respLabel}:`, err);
        }
      }

      // 3. Box-Cox Power Transform
      if (wantBoxCox) {
        stepDone += 1;
        onProgress?.({
          done: stepDone,
          total: totalPlanned,
          label: isTh ? `กราฟ Box-Cox (${respLabel})` : `Box-Cox Plot (${respLabel})`,
        });
        try {
          const bc = diag?.box_cox;
          const validBcPts =
            bc && Array.isArray(bc.lambdas) && Array.isArray(bc.ln_residuals)
              ? bc.lambdas.filter((l, i) => Number.isFinite(l) && Number.isFinite(bc.ln_residuals[i])).length
              : 0;
          if (validBcPts >= 2) {
            host.innerHTML = '';
            const title = isTh
              ? `กราฟการแปลงกำลัง Box-Cox — ${respLabel}`
              : `Box-Cox Plot for Power Transforms — ${respLabel}`;
            const svg = svg2d.renderBoxCoxPlot(host, bc, {
              theme: 'light',
              width: 720,
              height: 460,
              title,
            });
            const png = await svgElementToPngBase64(svg, 2);
            if (png) {
              const bestLamStr = Number.isFinite(bc.best_lambda) ? bc.best_lambda.toFixed(2) : '—';
              captured.push({
                title,
                caption: isTh
                  ? `กราฟ Box-Cox Power Transform สำหรับ ${respLabel} (ค่า λ เหมาะสุด ≈ ${bestLamStr})`
                  : `Box-Cox power transform profile for ${respLabel} (best λ ≈ ${bestLamStr}).`,
                png_base64: png,
              });
            }
          }
        } catch (err) {
          console.warn(`[report-builder] Box-Cox capture failed for ${respLabel}:`, err);
        }
      }

      // 4. 2D Response Contour
      if (canContour) {
        stepDone += 1;
        onProgress?.({
          done: stepDone,
          total: totalPlanned,
          label: isTh ? `กราฟ 2D Contour (${respLabel})` : `2D Contour (${respLabel})`,
        });
        try {
          const surf = await api.modelGraphs({
            table,
            config: cfg,
            graph_type: 'Surface',
            factor_x: contourX,
            factor_y: contourY,
            held_values: heldValues,
            resolution: 41,
            alpha: cfg.alpha ?? 0.05,
          });
          if (
            Array.isArray(surf?.x_values) &&
            surf.x_values.length >= 2 &&
            Array.isArray(surf?.y_values) &&
            surf.y_values.length >= 2 &&
            Array.isArray(surf?.z_grid) &&
            surf.z_grid.length >= 2
          ) {
            const fxId = surf.factor_x_id || factors[contourX]?.id || 'A';
            const fxName = surf.factor_x_name || factors[contourX]?.name || 'Factor X';
            const fyId = surf.factor_y_id || factors[contourY]?.id || 'B';
            const fyName = surf.factor_y_name || factors[contourY]?.name || 'Factor Y';
            const axisSub = `${fxId}: ${fxName} × ${fyId}: ${fyName}`;

            host.innerHTML = '';
            const title = isTh
              ? `กราฟเส้นชั้นความสูง 2 มิติ — ${respLabel}`
              : `2D Response Contour — ${respLabel}`;
            const svg = svg2d.renderContourPlot(host, surf, {
              theme: 'light',
              colormap: 'design-expert',
              width: 720,
              height: 480,
              title,
              subtitle: axisSub,
            });
            const png = await svgElementToPngBase64(svg, 2);
            if (png) {
              captured.push({
                title,
                caption: isTh
                  ? `กราฟเส้นชั้นความสูง 2 มิติของ ${respLabel} เทียบปัจจัย ${axisSub}`
                  : `2D response surface contour plot of ${respLabel} over ${axisSub}.`,
                png_base64: png,
              });
            }
          }
        } catch (err) {
          console.warn(`[report-builder] 2D Contour capture failed for ${respLabel}:`, err);
        }
      }
    }
  } finally {
    host.remove();
  }

  return captured;
}

function openReportBuilderModal() {
  if (!state.design) {
    toast(t('app.noDesign'), 'warn');
    return;
  }
  closePopover();

  const isTh = state.lang === 'th';
  const design = state.design;
  const responses = design.responses || [];
  const activeIdx = Math.max(0, Math.min(Math.max(0, responses.length - 1), Number(state.activeResponseIdx) || 0));
  const activeResp = responses[activeIdx];
  const activeRespLabel = activeResp
    ? `${activeResp.id || `R${activeIdx + 1}`}: ${activeResp.name || ''}`
    : isTh
      ? 'ไม่มีผลตอบสนอง'
      : 'No response';
  const numericFactorCount = (design.factors || []).filter(isNumericFactor).length;
  const hasContourSupport = numericFactorCount >= 2;
  const savedMeta = readReportMeta();

  let selectedFormat = 'docx';
  let selectedReportLang = state.lang === 'th' ? 'th' : 'en';
  let selectedScope = 'active'; // 'active' | 'all'

  const bodyEl = document.createElement('div');
  bodyEl.id = 'report-builder-modal';
  bodyEl.className = 'flex-col gap-3';

  bodyEl.innerHTML = `
    <div class="alert-info" style="margin:0;">
      <span class="alert-icon">📘</span>
      <div class="alert-content">
        <div class="alert-title">${escapeHtml(
          isTh
            ? 'สร้างรายงานวิจัยมาตรฐานพร้อมรูปกราฟความละเอียดสูง (High-DPI PNG)'
            : 'Publication-Grade DOE Report with Embedded High-DPI Charts'
        )}</div>
        <div class="alert-body">${escapeHtml(
          isTh
            ? 'ระบบจะเรนเดอร์กราฟวินิจฉัยและเส้นชั้นความสูงบนพื้นหลังสีขาวสะอาด (2× Retina PNG) และฝังลงในไฟล์ Word (.docx) หรือ HTML พร้อมพิมพ์โดยอัตโนมัติ'
            : 'Automatically rasterizes clean white-background (2× high-DPI PNG) diagnostic & contour charts and embeds them directly into Microsoft Word (.docx) or print-ready HTML.'
        )}</div>
      </div>
    </div>

    <div class="form-grid" style="grid-template-columns:repeat(auto-fit,minmax(220px,1fr));gap:12px;">
      <div class="form-field">
        <label class="form-label">${escapeHtml(isTh ? 'รูปแบบไฟล์รายงาน' : 'Output Format')}</label>
        <div class="glass-segmented" id="rb-format-seg" role="group" aria-label="Output Format">
          <button type="button" class="glass-segmented-btn active" data-rb-format="docx">Word (.docx)</button>
          <button type="button" class="glass-segmented-btn" data-rb-format="html_report">Print / PDF (.html)</button>
        </div>
      </div>

      <div class="form-field">
        <label class="form-label">${escapeHtml(isTh ? 'ภาษาในรายงาน' : 'Report Language')}</label>
        <div class="glass-segmented" id="rb-lang-seg" role="group" aria-label="Report Language">
          <button type="button" class="glass-segmented-btn ${selectedReportLang === 'en' ? 'active' : ''}" data-rb-lang="en">English (EN)</button>
          <button type="button" class="glass-segmented-btn ${selectedReportLang === 'th' ? 'active' : ''}" data-rb-lang="th">ภาษาไทย (TH)</button>
        </div>
      </div>
    </div>

    <div class="form-grid" style="grid-template-columns:repeat(2,minmax(0,1fr));gap:12px;">
      <div class="form-field">
        <label class="form-label" for="rb-author">${escapeHtml(isTh ? 'ผู้วิจัย / ผู้จัดทำ (Author)' : 'Author / Researcher')}</label>
        <input type="text" id="rb-author" class="glass-input sm" value="${escapeHtml(savedMeta.author)}" placeholder="${escapeHtml(isTh ? 'เช่น ดร. สมชาย วิจัยดี' : 'e.g., Dr. Jane Doe')}" />
      </div>
      <div class="form-field">
        <label class="form-label" for="rb-org">${escapeHtml(isTh ? 'หน่วยงาน / ห้องปฏิบัติการ (Organization)' : 'Organization / Laboratory')}</label>
        <input type="text" id="rb-org" class="glass-input sm" value="${escapeHtml(savedMeta.organization)}" placeholder="${escapeHtml(isTh ? 'เช่น ภาควิชาวิศวกรรมเคมี' : 'e.g., Process R&D Laboratory')}" />
      </div>
    </div>

    <div class="glass-card" style="padding:12px 14px;">
      <div class="flex items-center justify-between gap-2" style="margin-bottom:8px;">
        <span class="form-label" style="margin:0;">${escapeHtml(isTh ? 'หัวข้อที่รวมในรายงาน (Sections)' : 'Report Sections')}</span>
        <span class="text-xs text-muted">${escapeHtml(design.name || '')}</span>
      </div>
      <div class="term-checklist">
        <label class="term-chip selected" style="cursor:pointer;">
          <input type="checkbox" id="rb-sec-summary" checked style="margin:0;" />
          <span>${escapeHtml(isTh ? 'สรุปแผนการทดลอง (Design Summary)' : 'Design Summary')}</span>
        </label>
        <label class="term-chip selected" style="cursor:pointer;">
          <input type="checkbox" id="rb-sec-runtable" checked style="margin:0;" />
          <span>${escapeHtml(isTh ? 'ตารางการทดลอง (Run Table)' : 'Run Table')}</span>
        </label>
        <label class="term-chip selected" style="cursor:pointer;">
          <input type="checkbox" id="rb-sec-anova" checked style="margin:0;" />
          <span>${escapeHtml(isTh ? 'ตาราง ANOVA และสัมประสิทธิ์' : 'ANOVA & Coefficients')}</span>
        </label>
        <label class="term-chip selected" style="cursor:pointer;">
          <input type="checkbox" id="rb-sec-equations" checked style="margin:0;" />
          <span>${escapeHtml(isTh ? 'สมการถดถอย (Coded / Actual)' : 'Coded / Actual Equations')}</span>
        </label>
        <label class="term-chip selected" style="cursor:pointer;">
          <input type="checkbox" id="rb-sec-alerts" checked style="margin:0;" />
          <span>${escapeHtml(isTh ? 'ข้อเสนอแนะและคำเตือนสถิติ' : 'Smart Alerts')}</span>
        </label>
      </div>
    </div>

    <div class="glass-card" style="padding:12px 14px;">
      <div class="flex items-center justify-between gap-2" style="margin-bottom:8px;flex-wrap:wrap;">
        <span class="form-label" style="margin:0;">${escapeHtml(
          isTh ? 'รูปกราฟความละเอียดสูงที่ต้องการฝัง (2× White PNG)' : 'Embedded High-DPI Charts (2× White PNG)'
        )}</span>
        ${
          responses.length > 1
            ? `
              <div class="glass-segmented" id="rb-scope-seg" role="group" aria-label="Chart Response Scope">
                <button type="button" class="glass-segmented-btn active" data-rb-scope="active">${escapeHtml(
                  isTh ? `เฉพาะ ${activeRespLabel}` : `Active (${activeRespLabel})`
                )}</button>
                <button type="button" class="glass-segmented-btn" data-rb-scope="all">${escapeHtml(
                  isTh ? `ทุกผลตอบสนอง (${responses.length})` : `All Responses (${responses.length})`
                )}</button>
              </div>
            `
            : `<span class="glass-badge badge-info">${escapeHtml(activeRespLabel)}</span>`
        }
      </div>
      <div class="term-checklist">
        <label class="term-chip selected" style="cursor:pointer;">
          <input type="checkbox" id="rb-chart-normal" checked style="margin:0;" />
          <span>${escapeHtml(isTh ? 'Normal Probability Plot' : 'Normal Probability Plot')}</span>
        </label>
        <label class="term-chip selected" style="cursor:pointer;">
          <input type="checkbox" id="rb-chart-respred" checked style="margin:0;" />
          <span>${escapeHtml(isTh ? 'Residuals vs. Predicted' : 'Residuals vs. Predicted')}</span>
        </label>
        <label class="term-chip selected" style="cursor:pointer;">
          <input type="checkbox" id="rb-chart-boxcox" checked style="margin:0;" />
          <span>${escapeHtml(isTh ? 'Box-Cox Power Transform' : 'Box-Cox Power Transform')}</span>
        </label>
        <label class="term-chip ${hasContourSupport ? 'selected' : ''}" style="cursor:${hasContourSupport ? 'pointer' : 'not-allowed'};opacity:${hasContourSupport ? '1' : '0.58'};">
          <input type="checkbox" id="rb-chart-contour" ${hasContourSupport ? 'checked' : 'disabled'} style="margin:0;" />
          <span>${escapeHtml(
            hasContourSupport
              ? isTh
                ? '2D Response Contour'
                : '2D Response Contour'
              : isTh
                ? '2D Contour (ต้องมีปัจจัยตัวเลข ≥ 2)'
                : '2D Contour (requires ≥ 2 numeric factors)'
          )}</span>
        </label>
      </div>
      <div class="text-xs text-muted" id="rb-chart-hint" style="margin-top:8px;"></div>
    </div>
  `;

  const footerEl = document.createElement('div');
  footerEl.className = 'flex items-center justify-between gap-2 w-full';
  footerEl.innerHTML = `
    <div id="rb-status" class="flex items-center gap-2 text-xs text-muted" style="min-height:20px;"></div>
    <div class="flex items-center gap-2">
      <button type="button" class="glass-btn" id="rb-cancel-btn" data-modal-close>${escapeHtml(
        isTh ? 'ยกเลิก' : 'Cancel'
      )}</button>
      <button type="button" class="glass-btn-primary" id="rb-generate-btn">${escapeHtml(
        isTh ? 'สร้างและดาวน์โหลดรายงาน' : 'Generate & Download'
      )}</button>
    </div>
  `;

  const syncChipStates = () => {
    bodyEl.querySelectorAll('.term-chip input[type="checkbox"]').forEach((chk) => {
      chk.closest('.term-chip')?.classList.toggle('selected', chk.checked);
    });
    const checkedCharts = [
      bodyEl.querySelector('#rb-chart-normal')?.checked,
      bodyEl.querySelector('#rb-chart-respred')?.checked,
      bodyEl.querySelector('#rb-chart-boxcox')?.checked,
      bodyEl.querySelector('#rb-chart-contour')?.checked,
    ].filter(Boolean).length;
    const respMult = selectedScope === 'all' ? Math.max(1, responses.length) : responses.length > 0 ? 1 : 0;
    const estTotal = checkedCharts * respMult;
    const hintEl = bodyEl.querySelector('#rb-chart-hint');
    if (hintEl) {
      if (estTotal === 0) {
        hintEl.textContent = isTh
          ? 'ไม่ได้เลือกรูปกราฟ — จะสร้างเฉพาะตารางสถิติและสมการ'
          : 'No charts selected — report will contain tables and equations only.';
      } else {
        hintEl.textContent = isTh
          ? `จะสร้างและฝังรูปกราฟความละเอียดสูงสูงสุด ${estTotal} รูป (กราฟ Box-Cox จะรวมเฉพาะเมื่อข้อมูลมีค่าบวก)`
          : `Up to ${estTotal} high-DPI chart figure${estTotal === 1 ? '' : 's'} will be embedded (Box-Cox included when response values are positive).`;
      }
    }
  };

  bodyEl.querySelector('#rb-format-seg')?.addEventListener('click', (ev) => {
    const btn = ev.target.closest('[data-rb-format]');
    if (!btn) return;
    selectedFormat = btn.dataset.rbFormat;
    bodyEl.querySelectorAll('[data-rb-format]').forEach((b) => {
      b.classList.toggle('active', b.dataset.rbFormat === selectedFormat);
    });
  });

  bodyEl.querySelector('#rb-lang-seg')?.addEventListener('click', (ev) => {
    const btn = ev.target.closest('[data-rb-lang]');
    if (!btn) return;
    selectedReportLang = btn.dataset.rbLang;
    bodyEl.querySelectorAll('[data-rb-lang]').forEach((b) => {
      b.classList.toggle('active', b.dataset.rbLang === selectedReportLang);
    });
  });

  bodyEl.querySelector('#rb-scope-seg')?.addEventListener('click', (ev) => {
    const btn = ev.target.closest('[data-rb-scope]');
    if (!btn) return;
    selectedScope = btn.dataset.rbScope;
    bodyEl.querySelectorAll('[data-rb-scope]').forEach((b) => {
      b.classList.toggle('active', b.dataset.rbScope === selectedScope);
    });
    syncChipStates();
  });

  bodyEl.querySelectorAll('.term-chip input[type="checkbox"]').forEach((chk) => {
    chk.addEventListener('change', syncChipStates);
  });
  syncChipStates();

  const close = openModal({
    title: isTh
      ? 'สร้างรายงานวิจัยพร้อมรูปกราฟ (Publication Report Builder)'
      : 'Publication Report Builder (w/ High-DPI Charts)',
    bodyEl,
    footerEl,
    size: 'lg',
  });

  const genBtn = footerEl.querySelector('#rb-generate-btn');
  const cancelBtn = footerEl.querySelector('#rb-cancel-btn');
  const statusEl = footerEl.querySelector('#rb-status');

  const setStatus = (msg, spinning = false) => {
    if (!statusEl) return;
    if (!msg) {
      statusEl.innerHTML = '';
      return;
    }
    statusEl.innerHTML = spinning
      ? `<span class="loading-spinner" style="width:14px;height:14px;border-width:2px;"></span><span>${escapeHtml(msg)}</span>`
      : `<span>${escapeHtml(msg)}</span>`;
  };

  genBtn.addEventListener('click', async () => {
    const author = bodyEl.querySelector('#rb-author')?.value?.trim() || '';
    const organization = bodyEl.querySelector('#rb-org')?.value?.trim() || '';
    writeReportMeta(author, organization);

    const include_summary = Boolean(bodyEl.querySelector('#rb-sec-summary')?.checked);
    const include_run_table = Boolean(bodyEl.querySelector('#rb-sec-runtable')?.checked);
    const include_anova = Boolean(bodyEl.querySelector('#rb-sec-anova')?.checked);
    const include_equations = Boolean(bodyEl.querySelector('#rb-sec-equations')?.checked);
    const include_alerts = Boolean(bodyEl.querySelector('#rb-sec-alerts')?.checked);

    const chartSelection = {
      normal: Boolean(bodyEl.querySelector('#rb-chart-normal')?.checked),
      resPred: Boolean(bodyEl.querySelector('#rb-chart-respred')?.checked),
      boxCox: Boolean(bodyEl.querySelector('#rb-chart-boxcox')?.checked),
      contour: Boolean(bodyEl.querySelector('#rb-chart-contour')?.checked),
    };
    const anyChartRequested =
      chartSelection.normal ||
      chartSelection.resPred ||
      chartSelection.boxCox ||
      chartSelection.contour;

    const targetRespIndices =
      selectedScope === 'all'
        ? responses.map((_, idx) => idx)
        : responses.length > 0
          ? [activeIdx]
          : [];

    genBtn.disabled = true;
    if (cancelBtn) cancelBtn.disabled = true;

    const t0 = performance.now();
    try {
      const analyses = getAllAnalysesForExport();
      let charts = [];

      if (anyChartRequested && targetRespIndices.length > 0) {
        const plannedPerResp = [
          chartSelection.normal,
          chartSelection.resPred,
          chartSelection.boxCox,
          chartSelection.contour && hasContourSupport,
        ].filter(Boolean).length;
        const plannedCount = plannedPerResp * targetRespIndices.length;
        setStatus(
          isTh
            ? `กำลังเรนเดอร์รูปกราฟความละเอียดสูง ${plannedCount} รูป...`
            : `Rendering ${plannedCount} high-DPI chart${plannedCount === 1 ? '' : 's'}...`,
          true
        );

        charts = await captureReportCharts({
          table: design,
          analyses,
          responseIndices: targetRespIndices,
          chartSelection,
          reportLang: selectedReportLang,
          onProgress: ({ done, total, label }) => {
            setStatus(
              isTh
                ? `กำลังสร้างกราฟ (${done}/${total}): ${label}...`
                : `Rendering chart (${done}/${total}): ${label}...`,
              true
            );
          },
        });
      }

      const extLabel = selectedFormat === 'docx' ? '.docx' : '.html';
      setStatus(
        isTh ? `กำลังสร้างไฟล์รายงาน ${extLabel}...` : `Building ${extLabel} report...`,
        true
      );

      const report_options = {
        author,
        organization,
        include_summary,
        include_run_table,
        include_anova,
        include_equations,
        include_alerts,
        include_charts: anyChartRequested && charts.length > 0,
        charts,
      };

      if (selectedFormat === 'docx') {
        const out = await api.exportBinaryBase64({
          format: 'docx',
          table: design,
          analyses,
          lang: selectedReportLang,
          report_options,
        });
        recordLatency(performance.now() - t0);
        const res = await downloadBase64(out.filename, out.base64, out.mime);
        if (res && res.cancelled) {
          genBtn.disabled = false;
          if (cancelBtn) cancelBtn.disabled = false;
          setStatus('');
          return;
        }
        close();
        const chartCount = charts.length;
        const msg =
          res?.path && isTauri()
            ? isTh
              ? `บันทึกรายงานแล้ว: ${res.path} (${chartCount} กราฟ)`
              : `Saved report: ${res.path} (${chartCount} embedded chart${chartCount === 1 ? '' : 's'})`
            : chartCount > 0
              ? isTh
                ? `ส่งออกรายงาน ${out.filename} พร้อมรูปกราฟ ${chartCount} รูปแล้ว`
                : `Exported ${out.filename} with ${chartCount} embedded chart${chartCount === 1 ? '' : 's'}`
              : isTh
                ? `ส่งออกรายงาน ${out.filename} แล้ว`
                : `Exported ${out.filename}`;
        toast(msg, 'good');
        return;
      }

      const out = await api.exportText({
        format: 'html_report',
        table: design,
        analyses,
        lang: selectedReportLang,
        report_options,
      });
      recordLatency(performance.now() - t0);
      const res = await downloadText(out.filename, out.content, out.mime);
      if (res && res.cancelled) {
        genBtn.disabled = false;
        if (cancelBtn) cancelBtn.disabled = false;
        setStatus('');
        return;
      }
      if (!isTauri()) {
        try {
          const blob = new Blob([out.content], { type: 'text/html;charset=utf-8' });
          const url = URL.createObjectURL(blob);
          window.open(url, '_blank', 'noopener');
          setTimeout(() => URL.revokeObjectURL(url), 60000);
        } catch {
          // Download already triggered above
        }
      }
      close();
      const chartCount = charts.length;
      const msg =
        res?.path && isTauri()
          ? isTh
            ? `บันทึกรายงานแล้ว: ${res.path} (${chartCount} กราฟ)`
            : `Saved report: ${res.path} (${chartCount} embedded chart${chartCount === 1 ? '' : 's'})`
          : chartCount > 0
            ? isTh
              ? `ส่งออกรายงาน ${out.filename} พร้อมรูปกราฟ ${chartCount} รูปแล้ว`
              : `Exported ${out.filename} with ${chartCount} embedded chart${chartCount === 1 ? '' : 's'}`
            : isTh
              ? `ส่งออกรายงาน ${out.filename} แล้ว`
              : `Exported ${out.filename}`;
      toast(msg, 'good');
    } catch (err) {
      setStatus('');
      genBtn.disabled = false;
      if (cancelBtn) cancelBtn.disabled = false;
      toast(err?.message || (isTh ? 'สร้างรายงานไม่สำเร็จ' : 'Failed to generate publication report'), 'error');
    }
  });
}

function parseDelimitedPreview(text, delim) {
  const lines = String(text || '')
    .replace(/\r\n/g, '\n')
    .replace(/\r/g, '\n')
    .split('\n')
    .filter((ln) => ln.trim().length > 0)
    .slice(0, 8);
  return lines.map((ln) => ln.split(delim).map((c) => c.trim().replace(/^"|"$/g, '')));
}

function detectDelimiterSimple(text) {
  const first = String(text || '').split(/\r?\n/).find((l) => l.trim().length > 0) || '';
  const tabs = (first.match(/\t/g) || []).length;
  const semis = (first.match(/;/g) || []).length;
  const commas = (first.match(/,/g) || []).length;
  if (tabs >= commas && tabs >= semis && tabs > 0) return '\t';
  if (semis > commas) return ';';
  return ',';
}

function openDelimitedImportModal({ fileName, formatHint, textContent, base64Content, initialHeaders, initialPreviewRows }) {
  const stem = fileName.replace(/\.[^.]+$/, '') || 'Imported Design';
  const isXlsx = formatHint === 'xlsx';
  const delim = isXlsx ? ',' : formatHint === 'tsv' ? '\t' : detectDelimiterSimple(textContent);
  const parsed = isXlsx ? null : parseDelimitedPreview(textContent, delim);
  const headers = isXlsx ? initialHeaders || [] : parsed?.[0] || [];
  const previewRows = isXlsx ? (initialPreviewRows || []).slice(0, 6) : (parsed || []).slice(1, 7);

  const looksLikeExportedCsv =
    !isXlsx &&
    headers.length >= 5 &&
    headers[0]?.toLowerCase() === 'std' &&
    headers[1]?.toLowerCase() === 'run' &&
    headers[2]?.toLowerCase() === 'block';

  // Default: last column is response
  const selectedRespCols = new Set();
  if (headers.length >= 2) {
    selectedRespCols.add(headers.length - 1);
  }

  let useExportedCsvMode = looksLikeExportedCsv;
  let exportedNumResponses = 1;

  const body = document.createElement('div');
  body.className = 'flex-col gap-3';

  const renderBody = () => {
    const colChecks = headers
      .map((h, i) => {
        const checked = selectedRespCols.has(i);
        return `
          <label class="term-chip ${checked ? 'selected' : ''}" style="cursor:pointer;">
            <input type="checkbox" data-col-idx="${i}" ${checked ? 'checked' : ''} style="margin:0;" />
            <span>${escapeHtml(h || `Col ${i + 1}`)}</span>
          </label>
        `;
      })
      .join('');

    const headCells = headers
      .map(
        (h, i) =>
          `<th class="${selectedRespCols.has(i) ? 'col-response' : 'col-factor'}">${escapeHtml(h || `Col ${i + 1}`)}</th>`
      )
      .join('');

    const rowMarkup = previewRows
      .map(
        (r) =>
          `<tr>${headers.map((_, i) => `<td>${escapeHtml(r[i] ?? '')}</td>`).join('')}</tr>`
      )
      .join('');

    body.innerHTML = `
      <div class="form-grid" style="grid-template-columns:1fr auto;">
        <div class="form-field">
          <label class="form-label">${escapeHtml(t('wizard.designName'))}</label>
          <input type="text" id="imp-design-name" class="glass-input sm" value="${escapeHtml(stem)}" />
        </div>
        ${
          !isXlsx
            ? `
              <div class="form-field" style="justify-content:flex-end;">
                <label class="flex items-center gap-2 text-xs" style="cursor:pointer;padding-bottom:6px;">
                  <input type="checkbox" id="imp-exported-mode" ${useExportedCsvMode ? 'checked' : ''} />
                  <span>LuminaDOE Exported CSV (Std/Run/Block/PointType)</span>
                </label>
              </div>
            `
            : ''
        }
      </div>

      ${
        useExportedCsvMode
          ? `
            <div class="form-field" style="max-width:260px;">
              <label class="form-label">${escapeHtml(t('import.responseCols'))}</label>
              <input type="number" id="imp-exported-nresp" class="glass-input sm num" min="1" max="${Math.max(1, headers.length - 4)}" value="${exportedNumResponses}" />
            </div>
          `
          : `
            <div class="flex-col gap-2">
              <span class="form-label">Select Response Column(s) (unchecked columns become Factors):</span>
              <div class="term-checklist" id="imp-col-checks">${colChecks}</div>
            </div>
          `
      }

      <div class="scientific-surface">
        <div class="scientific-surface-header">
          <span class="scientific-surface-title">Preview (${previewRows.length} sample rows)</span>
        </div>
        <div class="stat-table-wrap">
          <table class="doe-grid">
            <thead><tr>${headCells}</tr></thead>
            <tbody>${rowMarkup}</tbody>
          </table>
        </div>
      </div>
    `;

    body.querySelector('#imp-exported-mode')?.addEventListener('change', (e) => {
      useExportedCsvMode = e.target.checked;
      renderBody();
    });
    body.querySelector('#imp-exported-nresp')?.addEventListener('change', (e) => {
      exportedNumResponses = Math.max(1, Number(e.target.value) || 1);
    });
    body.querySelectorAll('[data-col-idx]').forEach((chk) => {
      chk.addEventListener('change', () => {
        const idx = Number(chk.dataset.colIdx);
        if (chk.checked) selectedRespCols.add(idx);
        else selectedRespCols.delete(idx);
        renderBody();
      });
    });
  };
  renderBody();

  const footer = document.createElement('div');
  footer.className = 'flex items-center gap-2';
  footer.innerHTML = `
    <button type="button" class="glass-btn" data-modal-close>${escapeHtml(t('common.cancel'))}</button>
    <button type="button" class="glass-btn-primary" id="imp-confirm-btn">${escapeHtml(t('import.action'))}</button>
  `;

  const close = openModal({
    title: `${t('import.title')} — ${fileName}`,
    bodyEl: body,
    footerEl: footer,
    size: 'lg',
  });

  footer.querySelector('#imp-confirm-btn').addEventListener('click', async () => {
    const designName = body.querySelector('#imp-design-name')?.value?.trim() || stem;
    const respCols = [...selectedRespCols].sort((a, b) => a - b);
    const btn = footer.querySelector('#imp-confirm-btn');
    btn.disabled = true;

    try {
      const t0 = performance.now();
      let res;
      if (isXlsx) {
        res = await api.importXlsxBase64({
          base64: base64Content,
          name: designName,
          response_cols: respCols.length > 0 ? respCols : null,
        });
      } else if (useExportedCsvMode) {
        res = await api.importText({
          format: 'exported_csv',
          content: textContent,
          name: designName,
          num_responses: exportedNumResponses,
        });
      } else {
        res = await api.importText({
          format: formatHint === 'tsv' ? 'tsv' : 'csv',
          content: textContent,
          name: designName,
          response_cols: respCols,
          num_responses: Math.max(1, respCols.length),
        });
      }
      recordLatency(performance.now() - t0);
      await setDesign(res.design, res.analyses || []);
      scheduleAutosaveDraft();
      close();
      navigate('sheet');
      toast(`Imported "${res.design.name}" (${res.design.rows.length} runs).`, 'good');
    } catch (err) {
      toast(err?.message || 'Import failed', 'error');
      btn.disabled = false;
    }
  });
}

async function handleImportFile(file) {
  if (!file) return;
  const name = file.name || 'imported';
  const ext = (name.split('.').pop() || '').toLowerCase();

  try {
    if (ext === 'doex' || ext === 'json') {
      const content = await fileToText(file);
      const t0 = performance.now();
      const res = await api.importText({ format: 'doex', content, name });
      recordLatency(performance.now() - t0);
      await setDesign(res.design, res.analyses || []);
      scheduleAutosaveDraft();
      navigate('sheet');
      toast(`Opened LuminaDOE project "${res.design.name}".`, 'good');
      return;
    }

    if (ext === 'dxpx' || ext === 'xml') {
      const content = await fileToText(file);
      const t0 = performance.now();
      const res = await api.importText({ format: 'dxpx', content, name });
      recordLatency(performance.now() - t0);
      await setDesign(res.design, res.analyses || []);
      scheduleAutosaveDraft();
      navigate('sheet');
      toast(`Imported Design-Expert file "${res.design.name}" (${res.design.rows.length} runs).`, 'good');
      return;
    }

    if (ext === 'xlsx') {
      const base64 = await fileToBase64(file);
      const t0 = performance.now();
      const probe = await api.importXlsxBase64({
        base64,
        name: name.replace(/\.[^.]+$/, ''),
        response_cols: null,
      });
      recordLatency(performance.now() - t0);
      openDelimitedImportModal({
        fileName: name,
        formatHint: 'xlsx',
        base64Content: base64,
        initialHeaders: probe.headers || [],
        initialPreviewRows: probe.preview_rows || [],
      });
      return;
    }

    // CSV / TSV / TXT
    const textContent = await fileToText(file);
    openDelimitedImportModal({
      fileName: name,
      formatHint: ext === 'tsv' ? 'tsv' : 'csv',
      textContent,
    });
  } catch (err) {
    toast(err?.message || `Failed to import ${name}`, 'error');
  }
}

/* ==========================================================================
   Sample Loader
   ========================================================================== */

async function loadBuiltInSample(sampleId, openTarget = 'analysis') {
  closePopover();
  try {
    const t0 = performance.now();
    const table = await api.loadSample(sampleId);
    recordLatency(performance.now() - t0);
    clearAutosaveDraft();
    await setDesign(table);
    if (openTarget === 'analysis' && (table.responses || []).length > 0) {
      navigate('analysis', { responseIdx: 0, analysisTab: 'anova' });
    } else {
      navigate('sheet');
    }
    toast(`Loaded "${table.name}" (${table.rows.length} runs).`, 'good');
  } catch (err) {
    toast(err?.message || `Failed to load sample "${sampleId}"`, 'error');
  }
}

/* ==========================================================================
   Shell Rendering (Top Ribbon, Left Nav Tree, Status Bar)
   ========================================================================== */

function renderProjectTitle() {
  if (!dom.projectNameEl) return;
  if (state.design) {
    dom.projectNameEl.textContent = state.design.name || 'Untitled Design';
    dom.projectNameEl.title = `${state.design.name} (${state.design.kind})`;
  } else {
    dom.projectNameEl.textContent = t('app.subtitle');
    dom.projectNameEl.title = '';
  }
}

function renderHealthPill() {
  if (!dom.ribbonHealthPill) return;
  const h = state.health;
  if (!h) {
    const label = t('app.connecting');
    dom.ribbonHealthPill.innerHTML = `
      <span class="status-dot warn"></span>
      <span class="health-pill-label">${escapeHtml(label)}</span>
    `;
    dom.ribbonHealthPill.title = label;
    return;
  }
  if (h.offline) {
    const label = t('app.offline');
    dom.ribbonHealthPill.innerHTML = `
      <span class="status-dot offline"></span>
      <span class="health-pill-label">${escapeHtml(label)}</span>
    `;
    dom.ribbonHealthPill.title = label;
    return;
  }
  const modeLbl = h.mode === 'tauri' ? 'Tauri' : 'Bridge';
  dom.ribbonHealthPill.innerHTML = `
    <span class="status-dot online"></span>
    <span class="health-pill-label">Rust doe_core · ${modeLbl}</span>
  `;
  dom.ribbonHealthPill.title = `${h.engine || 'LuminaDOE doe_core'} v${h.version || '0.2.0'} (${modeLbl})`;
}

function renderRibbonLabels() {
  const setTxt = (id, txt) => {
    const el = document.getElementById(id);
    if (el) el.textContent = txt;
  };
  setTxt('ribbon-new-label', t('ribbon.newDesign'));
  setTxt('ribbon-samples-label', t('ribbon.samples'));
  setTxt('ribbon-import-label', t('ribbon.import'));
  setTxt('ribbon-export-label', t('ribbon.export'));
  setTxt('ribbon-dock-label', t('ribbon.toggleDock'));

  if (dom.ribbonGlassSeg) {
    dom.ribbonGlassSeg.querySelectorAll('[data-glass-mode]').forEach((btn) => {
      const m = btn.dataset.glassMode;
      btn.classList.toggle('active', state.glassMode === m);
    });
  }
  if (dom.ribbonLangSeg) {
    dom.ribbonLangSeg.querySelectorAll('[data-lang]').forEach((btn) => {
      btn.classList.toggle('active', state.lang === btn.dataset.lang);
    });
  }
  if (dom.ribbonThemeBtn) {
    const isDark = state.theme === 'dark';
    dom.ribbonThemeBtn.innerHTML = isDark
      ? `<span>☾</span> <span>${escapeHtml(t('ribbon.themeDark'))}</span>`
      : `<span>☀</span> <span>${escapeHtml(t('ribbon.themeLight'))}</span>`;
    dom.ribbonThemeBtn.title = isDark
      ? 'Dark Obsidian (Ctrl+Shift+D to switch)'
      : 'Light Crystal (Ctrl+Shift+D to switch)';
  }
}

function renderNavTree() {
  if (!dom.navScroll) return;
  const d = state.design;
  const runStats = getActiveRunStats(d);
  const responses = d?.responses || [];
  const topD = state.lastOptSolutions?.[0]?.overall_desirability;

  const isActive = (node, rIdx = null) => {
    if (state.activeNode !== node) return false;
    if (node === 'analysis' && rIdx !== null) {
      return state.activeResponseIdx === rIdx;
    }
    return true;
  };

  const respItems =
    responses.length > 0
      ? responses
          .map((r, idx) => {
            const cachedAnova = state.anovaCache?.[idx];
            const r2 = cachedAnova?.fit_stats?.r_squared;
            const meta = Number.isFinite(r2)
              ? `<span class="nav-item-meta">R²=${r2.toFixed(2)}</span>`
              : r.units
                ? `<span class="nav-item-meta">${escapeHtml(r.units)}</span>`
                : '';
            return `
              <button type="button" class="glass-nav-item ${isActive('analysis', idx) ? 'active' : ''}" data-nav-node="analysis" data-resp-idx="${idx}">
                <span class="nav-item-icon" style="color:var(--accent-emerald);">ƒ</span>
                <span class="nav-item-label">${escapeHtml(r.id)}: ${escapeHtml(r.name)}</span>
                ${meta}
              </button>
            `;
          })
          .join('')
      : `<div class="text-xs text-muted" style="padding:4px 10px;">${escapeHtml(t('app.noDesign'))}</div>`;

  dom.navScroll.innerHTML = `
    <div class="nav-section">
      <div class="nav-section-title">${escapeHtml(t('nav.design'))}</div>
      <div class="nav-tree">
        <button type="button" class="glass-nav-item ${isActive('summary') ? 'active' : ''}" data-nav-node="summary">
          <span class="nav-item-icon">◈</span>
          <span class="nav-item-label">${escapeHtml(t('nav.summary'))}</span>
        </button>
        <button type="button" class="glass-nav-item ${isActive('sheet') ? 'active' : ''}" data-nav-node="sheet">
          <span class="nav-item-icon">⊞</span>
          <span class="nav-item-label">${escapeHtml(t('nav.sheet'))}</span>
          ${d ? `<span class="nav-item-meta">${runStats.active}/${runStats.total}</span>` : ''}
        </button>
        <button type="button" class="glass-nav-item ${isActive('notes') ? 'active' : ''}" data-nav-node="notes">
          <span class="nav-item-icon">✎</span>
          <span class="nav-item-label">${escapeHtml(t('nav.notes'))}</span>
        </button>
      </div>
    </div>

    <div class="nav-section">
      <div class="nav-section-title">${escapeHtml(t('nav.evaluation'))}</div>
      <div class="nav-tree">
        <button type="button" class="glass-nav-item ${isActive('evaluation') ? 'active' : ''}" data-nav-node="evaluation">
          <span class="nav-item-icon">◫</span>
          <span class="nav-item-label">${escapeHtml(t('eval.title'))}</span>
        </button>
      </div>
    </div>

    <div class="nav-section">
      <div class="nav-section-title">${escapeHtml(t('nav.analysis'))}</div>
      <div class="nav-tree">${respItems}</div>
    </div>

    <div class="nav-section">
      <div class="nav-section-title">${escapeHtml(t('nav.optimization'))}</div>
      <div class="nav-tree">
        <button type="button" class="glass-nav-item ${isActive('numerical') ? 'active' : ''}" data-nav-node="numerical">
          <span class="nav-item-icon">✦</span>
          <span class="nav-item-label">${escapeHtml(t('nav.numerical'))}</span>
          ${Number.isFinite(topD) ? `<span class="nav-item-meta" style="color:var(--accent-emerald);">D=${topD.toFixed(2)}</span>` : ''}
        </button>
        <button type="button" class="glass-nav-item ${isActive('graphical') ? 'active' : ''}" data-nav-node="graphical">
          <span class="nav-item-icon">◎</span>
          <span class="nav-item-label">${escapeHtml(t('nav.graphical'))}</span>
        </button>
      </div>
    </div>

    <div class="nav-section">
      <div class="nav-section-title">${escapeHtml(t('nav.postAnalysis'))}</div>
      <div class="nav-tree">
        <button type="button" class="glass-nav-item ${isActive('pointPrediction') ? 'active' : ''}" data-nav-node="pointPrediction">
          <span class="nav-item-icon">⌖</span>
          <span class="nav-item-label">${escapeHtml(t('nav.pointPrediction'))}</span>
        </button>
        <button type="button" class="glass-nav-item ${isActive('confirmation') ? 'active' : ''}" data-nav-node="confirmation">
          <span class="nav-item-icon">✓</span>
          <span class="nav-item-label">${escapeHtml(t('nav.confirmation'))}</span>
        </button>
      </div>
    </div>
  `;

  dom.navScroll.querySelectorAll('[data-nav-node]').forEach((btn) => {
    btn.addEventListener('click', () => {
      const node = btn.dataset.navNode;
      if (node === 'analysis') {
        navigate('analysis', { responseIdx: Number(btn.dataset.respIdx) || 0 });
      } else {
        navigate(node);
      }
    });
  });

  const wizFooterBtn = document.getElementById('nav-wizard-btn');
  if (wizFooterBtn) {
    wizFooterBtn.classList.toggle('active', state.activeNode === 'wizard');
    wizFooterBtn.textContent = `+ ${t('nav.wizard')}`;
  }
}

function renderStatusBar() {
  if (!dom.statusLeft || !dom.statusRight) return;
  const d = state.design;
  const online = state.health && !state.health.offline;

  if (d) {
    const rs = getActiveRunStats(d);
    const runTxt =
      rs.ignored > 0 ? `${rs.active}/${rs.total} runs` : `${rs.total} runs`;
    dom.statusLeft.innerHTML = `
      <span class="status-item">
        <span class="status-dot ${online ? 'online' : 'warn'}"></span>
        <strong>${escapeHtml(d.name)}</strong>
      </span>
      <span class="status-item">${runTxt} · ${(d.factors || []).length} factors · ${(d.responses || []).length} responses · ${escapeHtml(d.kind)}</span>
    `;
  } else {
    dom.statusLeft.innerHTML = `
      <span class="status-item">
        <span class="status-dot ${online ? 'online' : 'warn'}"></span>
        <span>${escapeHtml(t('app.noDesign'))}</span>
      </span>
    `;
  }

  const glassLabel =
    state.glassMode === 'optical'
      ? 'Optical Refraction'
      : state.glassMode === 'balanced'
        ? 'Balanced Glass'
        : 'Scientific Flat';
  const themeLabel = state.theme === 'dark' ? 'Dark Obsidian' : 'Light Crystal';
  const latTxt =
    state.lastLatencyMs !== null
      ? `Rust Engine: ${state.lastLatencyMs.toFixed(1)} ms`
      : `Mode: ${getTransportMode()}`;

  dom.statusRight.innerHTML = `
    <span class="status-item">${glassLabel}</span>
    <span class="status-item">· ${themeLabel}</span>
    <span class="status-item">· ${latTxt}</span>
  `;
}

function openSamplesPopover(anchor) {
  const wrap = document.createElement('div');
  wrap.className = 'flex-col gap-1';
  const samples = state.samples || [];

  if (samples.length === 0) {
    wrap.innerHTML = `<div class="p-3 text-xs text-muted">Loading benchmark samples...</div>`;
  } else {
    samples.forEach((s) => {
      const btn = document.createElement('button');
      btn.type = 'button';
      btn.className = 'glass-nav-item';
      btn.style.flexDirection = 'column';
      btn.style.alignItems = 'flex-start';
      btn.style.gap = '3px';
      const desc = state.lang === 'th' ? s.description_th || s.description_en : s.description_en;
      btn.innerHTML = `
        <div class="flex items-center justify-between w-full gap-2">
          <strong style="font-size:12.5px;">${escapeHtml(s.title)}</strong>
          <span class="glass-badge badge-info">${s.runs}r · ${s.factors}f · ${s.responses}y</span>
        </div>
        <div class="text-xs text-muted" style="white-space:normal;line-height:1.35;">${escapeHtml(desc.slice(0, 125))}${desc.length > 125 ? '…' : ''}</div>
      `;
      btn.addEventListener('click', () => loadBuiltInSample(s.id, 'analysis'));
      wrap.appendChild(btn);
    });
  }

  return openPopover(anchor, wrap);
}

function openExportPopover(anchor) {
  const wrap = document.createElement('div');
  wrap.className = 'flex-col gap-1';
  const isTh = state.lang === 'th';

  const items = [
    {
      fmt: 'report_builder',
      icon: '📘',
      label: isTh
        ? 'สร้างรายงานพร้อมรูปกราฟ (.docx / .html)...'
        : 'Publication Report Builder (w/ Charts)...',
      hint: isTh ? 'Word / HTML + PNG' : 'Word / HTML + PNG',
      isBuilder: true,
    },
    { fmt: 'doex', icon: '💾', label: t('ribbon.exportDoex'), hint: 'Full project + models (Ctrl+S)' },
    { fmt: 'xlsx', icon: '📊', label: t('ribbon.exportXlsx'), hint: 'Design + ANOVA sheets' },
    { fmt: 'docx', icon: '📄', label: t('ribbon.exportDocx'), hint: 'Quick APA / Journal report' },
    { fmt: 'html_report', icon: '🖨', label: t('ribbon.exportHtml'), hint: 'Quick print-ready PDF/HTML' },
    { fmt: 'csv', icon: '📑', label: t('ribbon.exportCsv'), hint: 'Comma-separated data' },
    { fmt: 'tsv', icon: '📋', label: t('ribbon.exportTsv'), hint: 'Tab-delimited Excel' },
  ];

  items.forEach((it) => {
    const btn = document.createElement('button');
    btn.type = 'button';
    btn.className = 'glass-nav-item';
    if (it.isBuilder) {
      btn.setAttribute('data-export-builder', 'true');
      btn.style.fontWeight = '600';
      btn.style.background = 'rgba(2, 132, 199, 0.10)';
      btn.style.border = '1px solid rgba(2, 132, 199, 0.24)';
    }
    btn.innerHTML = `
      <span class="nav-item-icon">${it.icon}</span>
      <span class="nav-item-label">${escapeHtml(it.label)}</span>
      <span class="nav-item-meta">${escapeHtml(it.hint)}</span>
    `;
    btn.addEventListener('click', () => {
      if (it.fmt === 'report_builder') {
        openReportBuilderModal();
      } else {
        handleExport(it.fmt);
      }
    });
    wrap.appendChild(btn);

    if (it.isBuilder) {
      const divider = document.createElement('div');
      divider.style.cssText = 'height:1px;margin:4px 6px;background:var(--border-subtle,rgba(148,163,184,0.22));';
      wrap.appendChild(divider);
    }
  });

  return openPopover(anchor, wrap);
}

function mountShell() {
  dom.app = document.getElementById('app');
  dom.toastContainer = document.getElementById('toast-container');
  dom.modalRoot = document.getElementById('modal-root');

  dom.app.innerHTML = `
    <div class="app-shell">
      <!-- Top Liquid Glass Ribbon -->
      <header class="top-ribbon glass-shell">
        <div class="brand-lockup">
          <button type="button" class="glass-btn glass-btn-ghost glass-btn-icon" id="ribbon-nav-toggle" title="${escapeHtml(t('ribbon.toggleNav'))}" aria-label="${escapeHtml(t('ribbon.toggleNav'))}">
            ☰
          </button>
          <div class="brand-logo" aria-hidden="true">
            <svg width="20" height="20" viewBox="0 0 24 24" fill="none">
              <polygon points="12,3 21,19 3,19" stroke="#ffffff" stroke-width="2" stroke-linejoin="round" />
              <polygon points="12,8 17,17.5 7,17.5" fill="#ffffff" fill-opacity="0.32" />
            </svg>
          </div>
          <div class="brand-meta">
            <span class="brand-title">LuminaDOE</span>
            <span class="brand-subtitle truncate" id="ribbon-project-title" style="max-width:210px;">Design of Experiments Studio</span>
          </div>
        </div>

        <div class="ribbon-actions">
          <button type="button" class="glass-btn-primary glass-btn-sm" id="ribbon-new-btn" style="height:30px;">
            <span>+</span> <span id="ribbon-new-label">${escapeHtml(t('ribbon.newDesign'))}</span>
          </button>
          <button type="button" class="glass-btn glass-btn-sm" id="ribbon-samples-btn" style="height:30px;">
            <span>🧪</span> <span id="ribbon-samples-label">${escapeHtml(t('ribbon.samples'))}</span> <span>▾</span>
          </button>
          <button type="button" class="glass-btn glass-btn-sm" id="ribbon-import-btn" style="height:30px;">
            <span>📥</span> <span id="ribbon-import-label">${escapeHtml(t('ribbon.import'))}</span>
          </button>
          <input type="file" id="ribbon-import-input" accept=".doex,.csv,.tsv,.xlsx,.dxpx,.json,.txt" style="display:none;" />
          <button type="button" class="glass-btn glass-btn-sm" id="ribbon-export-btn" style="height:30px;">
            <span>📤</span> <span id="ribbon-export-label">${escapeHtml(t('ribbon.export'))}</span> <span>▾</span>
          </button>
        </div>

        <div class="ribbon-controls">
          <div class="glass-segmented" id="ribbon-glass-seg" role="group" aria-label="Glass Mode" title="${escapeHtml(t('tooltip.glassMode'))}">
            <button type="button" class="glass-segmented-btn" data-glass-mode="optical">Optical</button>
            <button type="button" class="glass-segmented-btn" data-glass-mode="balanced">Balanced</button>
            <button type="button" class="glass-segmented-btn" data-glass-mode="flat">Flat</button>
          </div>

          <button type="button" class="glass-btn glass-btn-sm" id="ribbon-theme-btn" style="height:28px;"></button>

          <div class="glass-segmented" id="ribbon-lang-seg" role="group" aria-label="Language">
            <button type="button" class="glass-segmented-btn" data-lang="en">EN</button>
            <button type="button" class="glass-segmented-btn" data-lang="th">TH</button>
          </div>

          <button type="button" class="glass-btn glass-btn-sm active" id="ribbon-dock-toggle" style="height:28px;" title="Toggle Right Factors Tool Dock">
            <span>🎛</span> <span id="ribbon-dock-label">${escapeHtml(t('ribbon.toggleDock'))}</span>
          </button>

          <button type="button" class="glass-btn glass-btn-sm" id="ribbon-help-btn" style="height:28px;min-width:28px;padding:0 8px;" title="Quick-Start Guide & Shortcuts (F1)">?</button>

          <span class="glass-pill" id="ribbon-health-pill" style="height:28px;"></span>
        </div>
      </header>

      <!-- Middle 3-Column Desktop Workspace -->
      <div class="app-workspace" id="app-workspace">
        <!-- Left Navigation Tree -->
        <aside class="nav-sidebar glass-panel" aria-label="Study Navigation">
          <div class="nav-scroll" id="nav-scroll"></div>
          <div class="nav-footer">
            <button type="button" class="glass-btn glass-btn-sm w-full" id="nav-wizard-btn">
              + ${escapeHtml(t('nav.wizard'))}
            </button>
          </div>
        </aside>

        <!-- Center Main Stage -->
        <main class="main-stage glass-panel">
          <div class="stage-body" id="stage-body"></div>
        </main>

        <!-- Right Factors Tool Dock -->
        <aside class="factors-dock glass-panel" id="factors-dock" aria-label="Factors Tool"></aside>
      </div>

      <!-- Bottom Status Bar -->
      <footer class="app-statusbar glass-shell">
        <div class="status-group" id="status-left"></div>
        <div class="status-group" id="status-right"></div>
      </footer>
    </div>
  `;

  dom.workspace = document.getElementById('app-workspace');
  dom.projectNameEl = document.getElementById('ribbon-project-title');
  dom.ribbonSamplesBtn = document.getElementById('ribbon-samples-btn');
  dom.ribbonExportBtn = document.getElementById('ribbon-export-btn');
  dom.ribbonImportInput = document.getElementById('ribbon-import-input');
  dom.ribbonHealthPill = document.getElementById('ribbon-health-pill');
  dom.ribbonGlassSeg = document.getElementById('ribbon-glass-seg');
  dom.ribbonThemeBtn = document.getElementById('ribbon-theme-btn');
  dom.ribbonLangSeg = document.getElementById('ribbon-lang-seg');
  dom.ribbonDockToggleBtn = document.getElementById('ribbon-dock-toggle');
  dom.ribbonNavToggleBtn = document.getElementById('ribbon-nav-toggle');
  dom.navScroll = document.getElementById('nav-scroll');
  dom.stageBody = document.getElementById('stage-body');
  dom.factorsDock = document.getElementById('factors-dock');
  dom.statusLeft = document.getElementById('status-left');
  dom.statusRight = document.getElementById('status-right');

  // Wire ribbon interactions
  document.getElementById('ribbon-new-btn').addEventListener('click', () => navigate('wizard'));
  document.getElementById('nav-wizard-btn').addEventListener('click', () => navigate('wizard'));
  document.getElementById('ribbon-help-btn').addEventListener('click', () => openQuickStartHelpModal());

  dom.ribbonSamplesBtn.addEventListener('click', (ev) => {
    ev.stopPropagation();
    if (activePopover && activePopover.dataset.kind === 'samples') {
      closePopover();
      return;
    }
    const pop = openSamplesPopover(dom.ribbonSamplesBtn);
    pop.dataset.kind = 'samples';
  });

  document.getElementById('ribbon-import-btn').addEventListener('click', () => {
    dom.ribbonImportInput.value = '';
    dom.ribbonImportInput.click();
  });

  dom.ribbonImportInput.addEventListener('change', (ev) => {
    const file = ev.target.files?.[0];
    if (file) handleImportFile(file);
  });

  dom.ribbonExportBtn.addEventListener('click', (ev) => {
    ev.stopPropagation();
    if (activePopover && activePopover.dataset.kind === 'export') {
      closePopover();
      return;
    }
    const pop = openExportPopover(dom.ribbonExportBtn);
    pop.dataset.kind = 'export';
  });

  dom.ribbonGlassSeg.addEventListener('click', (ev) => {
    const btn = ev.target.closest('[data-glass-mode]');
    if (!btn) return;
    const mode = applyOpticalGlassMode(btn.dataset.glassMode);
    state.glassMode = mode;
    renderRibbonLabels();
    renderStatusBar();
  });

  const toggleTheme = () => {
    const next = state.theme === 'dark' ? 'light' : 'dark';
    state.theme = next;
    state.theme = applyOpticalTheme(next);
    renderRibbonLabels();
    renderStatusBar();

    // Preserve live 3D surfaces in-place when `luminadoe:theme-change` already repainted them
    // (avoids tearing down WebGL2 contexts or resetting the user's 3D camera angle).
    const live3dRoot = dom.stageBody?.querySelector(
      '[data-backend="webgl2"], [data-backend="canvas2d"]'
    );
    const has2DSvgCharts = Boolean(
      dom.stageBody?.querySelector('svg.doe-chart, .chart-svg-host svg')
    );
    const live3dUpdatedInPlace = Boolean(
      live3dRoot && live3dRoot.dataset.theme === state.theme
    );

    if (live3dUpdatedInPlace && (!has2DSvgCharts || state.activeNode === 'evaluation')) {
      return;
    }
    renderActiveStage(); // re-renders charts with calibrated light/dark palettes
  };

  dom.ribbonThemeBtn.addEventListener('click', toggleTheme);

  dom.ribbonLangSeg.addEventListener('click', (ev) => {
    const btn = ev.target.closest('[data-lang]');
    if (!btn) return;
    const lang = applyI18nLang(btn.dataset.lang);
    state.lang = lang;
    refreshAll();
  });

  dom.ribbonDockToggleBtn.addEventListener('click', () => {
    state.dockCollapsed = !state.dockCollapsed;
    dom.workspace.classList.toggle('dock-collapsed', state.dockCollapsed);
    dom.ribbonDockToggleBtn.classList.toggle('active', !state.dockCollapsed);
  });

  dom.ribbonNavToggleBtn.addEventListener('click', () => {
    state.navCollapsed = !state.navCollapsed;
    dom.workspace.classList.toggle('nav-collapsed', state.navCollapsed);
  });

  // Dismiss popovers on outside click
  document.addEventListener('click', (ev) => {
    if (activePopover && !activePopover.contains(ev.target)) {
      closePopover();
    }
  });

  // Global Drag & Drop file import (.doex, .dxpx, .xlsx, .csv, .tsv)
  installGlobalFileDropZone();

  // Global keyboard shortcuts
  document.addEventListener('keydown', (ev) => {
    if (ev.key === 'Escape') {
      closePopover();
      closeModal();
      return;
    }
    if (ev.key === 'F1') {
      ev.preventDefault();
      openQuickStartHelpModal();
      return;
    }
    const mod = ev.ctrlKey || ev.metaKey;
    if (mod && !ev.shiftKey && ev.key.toLowerCase() === 's') {
      ev.preventDefault();
      handleExport('doex');
      return;
    }
    if (mod && !ev.shiftKey && ev.key.toLowerCase() === 'o') {
      ev.preventDefault();
      dom.ribbonImportInput.value = '';
      dom.ribbonImportInput.click();
      return;
    }
    if (mod && ev.shiftKey && ev.key.toLowerCase() === 'd') {
      ev.preventDefault();
      toggleTheme();
    }
  });

  // Flush any pending debounced autosave draft if the window closes or reloads immediately after an edit
  window.addEventListener('pagehide', flushAutosaveDraft);
}

function openQuickStartHelpModal() {
  closePopover();
  const isTh = state.lang === 'th';
  const title = isTh
    ? 'คู่มือเริ่มต้นใช้งาน LuminaDOE (Quick-Start)'
    : 'LuminaDOE Quick-Start Guide & Shortcuts';

  const body = isTh
    ? `
      <div class="flex-col gap-3" style="font-size:13px;line-height:1.6;">
        <div class="alert-info">
          <span class="alert-icon">⚡</span>
          <div class="alert-content">
            <div class="alert-title">เอนจินสถิติ Pure-Rust ออฟไลน์ 100% (v0.2.0)</div>
            <div class="alert-body">คำนวณ Type III ANOVA, Box-Cox, Auto Reduction + Hierarchy, Tukey / Dunnett / Games-Howell Post-Hoc, DSD &amp; D-Optimal, Augment Design, WebGL2 3D Surface และ Multi-Response Desirability เทียบเท่ามาตรฐาน Design-Expert โดยข้อมูลไม่ถูกส่งออกนอกเครื่อง</div>
          </div>
        </div>
        <div>
          <strong>ขั้นตอนการใช้งาน 4 สเต็ป:</strong>
          <ol style="margin:6px 0 0 18px;padding:0;">
            <li><strong>สร้างหรือนำเข้าแผนการทดลอง:</strong> กด <code>+ สร้างการทดลองใหม่</code> (รองรับ CCD, Box-Behnken, <strong>DSD (Definitive Screening)</strong>, <strong>D-Optimal</strong>, 2-Level Full/Fractional, Plackett-Burman, General ANOVA) หรือ <strong>ลากไฟล์</strong> <code>.xlsx</code>, <code>.csv</code>, <code>.doex</code>, <code>.dxpx</code> มาวางในหน้าต่างนี้ได้เลย</li>
            <li><strong>กรอกผลทดลองและต่อยอดแผน (Augment Design):</strong> เปิด <em>ตารางการทดลอง</em> แล้ววางข้อมูลจาก Excel ด้วย <code>Ctrl+V</code>, ติ๊ก <code>Ignore</code> เพื่อยกเว้น Run ผิดปกติ หรือใช้ <strong>Augment Design</strong> (Fold-over / เพิ่มจุด Axial เป็น CCD / เพิ่ม Center Points)</li>
            <li><strong>วิเคราะห์ 7 แท็บ:</strong> ไล่จาก <em>Transform (Box-Cox) → Fit Summary → Model (Auto Reduction) → ANOVA &amp; Post-Hoc (Levene/Bartlett, Dunnett, Games-Howell) → Diagnostics → Model Graphs (2D Contour / 3D Surface)</em> พร้อมเลื่อน Slider ด้านขวาแบบเรียลไทม์</li>
            <li><strong>หาสภาวะเหมาะสุดและส่งออกรายงาน:</strong> ใช้ <em>Optimization (Numerical / Overlay Sweet Spot)</em> → <em>Confirmation</em> แล้วกด <code>ส่งออก → สร้างรายงานพร้อมรูปกราฟ</code> เพื่อสร้างรายงาน Word (<code>.docx</code>) / HTML พร้อมรูปกราฟความละเอียดสูง (High-DPI PNG), Excel (<code>.xlsx</code>), หรือรูป <code>PNG 600 DPI / SVG</code></li>
          </ol>
        </div>
        <div style="display:grid;grid-template-columns:repeat(2,minmax(0,1fr));gap:8px;">
          <div class="glass-card" style="padding:10px 12px;">
            <div class="text-xs text-muted">คีย์ลัด (Shortcuts)</div>
            <div style="margin-top:4px;"><code>Ctrl+S</code> บันทึกโปรเจกต์ <code>.doex</code><br/><code>Ctrl+O</code> นำเข้าไฟล์ข้อมูล<br/><code>Ctrl+Shift+D</code> สลับโหมด สว่าง/มืด<br/><code>F1</code> เปิดคู่มือนี้ · <code>Esc</code> ปิดหน้าต่าง</div>
          </div>
          <div class="glass-card" style="padding:10px 12px;">
            <div class="text-xs text-muted">เกณฑ์คุณภาพโมเดลแนะนำ</div>
            <div style="margin-top:4px;">• Model <code>p &lt; 0.05</code> (Significant)<br/>• Lack of Fit <code>p ≥ 0.05</code> (Not Sig.)<br/>• <code>|Adj R² - Pred R²| &lt; 0.20</code><br/>• <code>Adeq Precision &gt; 4.0</code></div>
          </div>
        </div>
      </div>
    `
    : `
      <div class="flex-col gap-3" style="font-size:13px;line-height:1.6;">
        <div class="alert-info">
          <span class="alert-icon">⚡</span>
          <div class="alert-content">
            <div class="alert-title">100% Offline Pure-Rust DOE &amp; ANOVA Engine (v0.2.0)</div>
            <div class="alert-body">Design-Expert-parity Type III ANOVA, Box-Cox transforms, hierarchical auto model reduction, Tukey / Dunnett / Games-Howell post-hoc, DSD &amp; D-Optimal designs, Augment Design, WebGL2 3D response surfaces, and Derringer-Suich multi-response optimization.</div>
          </div>
        </div>
        <div>
          <strong>4-Step Scientific Workflow:</strong>
          <ol style="margin:6px 0 0 18px;padding:0;">
            <li><strong>Create or Import Design:</strong> Click <code>+ New Design</code> (CCD, Box-Behnken, <strong>DSD / Definitive Screening</strong>, <strong>D-Optimal</strong>, 2-Level Full/Fractional, Plackett-Burman, General Factorial) or <strong>drag &amp; drop</strong> any <code>.xlsx</code>, <code>.csv</code>, <code>.doex</code>, or <code>.dxpx</code> file onto this window.</li>
            <li><strong>Enter Measurements &amp; Augment:</strong> Open <em>Design Sheet</em> and paste directly from Excel (<code>Ctrl+V</code>), toggle <code>Ignore</code> on outlier runs, or use <strong>Augment Design</strong> (Fold-Over, Add Axial to CCD, Add Center Points, Replicate Runs).</li>
            <li><strong>Analyze (7-Step Ribbon):</strong> Follow <em>Transform (Box-Cox) → Fit Summary → Model (Auto Reduction) → ANOVA &amp; Post-Hoc (Levene/Bartlett, Dunnett, Games-Howell) → Diagnostics → Model Graphs (2D Contour / 3D Surface)</em> with live Factors Tool sliders.</li>
            <li><strong>Optimize &amp; Publish:</strong> Run <em>Numerical Optimization</em> &amp; <em>Graphical Overlay (Sweet Spot)</em>, verify with <em>Confirmation Runs</em>, and open <code>Export → Publication Report Builder</code> for <strong>embedded-chart <code>.docx</code> / HTML reports</strong> (with high-DPI PNGs), <code>.xlsx</code>, or clean white <code>PNG 600 DPI / SVG</code> charts.</li>
          </ol>
        </div>
        <div style="display:grid;grid-template-columns:repeat(2,minmax(0,1fr));gap:8px;">
          <div class="glass-card" style="padding:10px 12px;">
            <div class="text-xs text-muted">Keyboard Shortcuts</div>
            <div style="margin-top:4px;"><code>Ctrl+S</code> Save <code>.doex</code> project<br/><code>Ctrl+O</code> Import file<br/><code>Ctrl+Shift+D</code> Toggle Light / Dark<br/><code>F1</code> Quick-Start Help · <code>Esc</code> Close</div>
          </div>
          <div class="glass-card" style="padding:10px 12px;">
            <div class="text-xs text-muted">Healthy Model Checklist</div>
            <div style="margin-top:4px;">• Model <code>p &lt; 0.05</code> (Significant)<br/>• Lack of Fit <code>p ≥ 0.05</code> (Not Sig.)<br/>• <code>|Adj R² - Pred R²| &lt; 0.20</code><br/>• <code>Adeq Precision &gt; 4.0</code></div>
          </div>
        </div>
      </div>
    `;

  const bodyEl = document.createElement('div');
  bodyEl.innerHTML = body;
  const footerEl = document.createElement('div');
  footerEl.className = 'flex items-center justify-end gap-2';
  const closeBtn = document.createElement('button');
  closeBtn.type = 'button';
  closeBtn.className = 'glass-btn-primary';
  closeBtn.id = 'help-close-btn';
  closeBtn.textContent = isTh ? 'เข้าใจแล้ว' : 'Got It';
  closeBtn.addEventListener('click', closeModal);
  footerEl.appendChild(closeBtn);

  openModal({ title, bodyEl, footerEl, size: 'lg' });
}

function installGlobalFileDropZone() {
  let dragDepth = 0;
  let overlay = document.getElementById('global-drop-overlay');
  if (!overlay) {
    overlay = document.createElement('div');
    overlay.id = 'global-drop-overlay';
    overlay.style.cssText =
      'position:fixed;inset:0;z-index:900;display:none;align-items:center;justify-content:center;' +
      'background:rgba(14,165,233,0.16);backdrop-filter:blur(8px);pointer-events:none;';
    overlay.innerHTML = `
      <div class="glass-modal" style="padding:28px 40px;text-align:center;border:2px dashed var(--accent-primary);">
        <div style="font-size:32px;margin-bottom:8px;">📥</div>
        <div style="font-size:16px;font-weight:700;" id="global-drop-title">Drop file to import into LuminaDOE</div>
        <div class="text-xs text-muted" style="margin-top:4px;">.xlsx · .csv · .tsv · .doex · .dxpx</div>
      </div>
    `;
    document.body.appendChild(overlay);
  }

  const hasFiles = (ev) => Array.from(ev.dataTransfer?.types || []).includes('Files');

  window.addEventListener('dragenter', (ev) => {
    if (!hasFiles(ev)) return;
    ev.preventDefault();
    dragDepth += 1;
    const titleEl = overlay.querySelector('#global-drop-title');
    if (titleEl) {
      titleEl.textContent =
        state.lang === 'th'
          ? 'วางไฟล์เพื่อนำเข้าสู่ LuminaDOE'
          : 'Drop file to import into LuminaDOE';
    }
    overlay.style.display = 'flex';
  });

  window.addEventListener('dragover', (ev) => {
    if (!hasFiles(ev)) return;
    ev.preventDefault();
  });

  window.addEventListener('dragleave', (ev) => {
    if (!hasFiles(ev)) return;
    dragDepth = Math.max(0, dragDepth - 1);
    if (dragDepth === 0) overlay.style.display = 'none';
  });

  window.addEventListener('drop', (ev) => {
    if (!hasFiles(ev)) return;
    ev.preventDefault();
    dragDepth = 0;
    overlay.style.display = 'none';
    const file = ev.dataTransfer?.files?.[0];
    if (file) handleImportFile(file);
  });
}

/* ==========================================================================
   Bootstrap Sequence
   ========================================================================== */

async function bootstrap() {
  // 0. Kick off Rust engine boot requests immediately so network I/O overlaps with
  //    optical glass initialization and (for fresh boot) pre-populates ANOVA cache
  //    before the first frame paints.
  const draft = readAutosaveDraft();
  const shouldPrefetchDefaultSample = !draft && !isTauri();
  const bootFetchT0 = performance.now();
  const bootFetchPromise = Promise.all([
    api.health().then(
      (value) => ({ ok: true, value }),
      (error) => ({ ok: false, error })
    ),
    api.listSamples().catch(() => []),
    takeLaunchFile().catch(() => null),
    shouldPrefetchDefaultSample
      ? api.loadSample('montgomery_ccd_chemical').then(
          async (table) => {
            let precomputedAnova = null;
            if ((table?.responses || []).length > 0 && (table?.factors || []).length > 0) {
              const defaultOrder = detectSuggestedDefaultOrder(table);
              const syncTerms = generateLocalTerms(table.factors, defaultOrder);
              const cfg = normalizeAnalysisConfig(null, 0, syncTerms, table);
              try {
                precomputedAnova = await api.analyzeAnova({ table, config: cfg });
              } catch {
                precomputedAnova = null;
              }
            }
            return { ok: true, table, precomputedAnova };
          },
          (error) => ({ ok: false, error })
        )
      : Promise.resolve(null),
  ]);

  // 1. Initialize Real-Optical Liquid Glass (Snell bevel filters + Fresnel specular tracker)
  initOpticalGlass();
  state.theme = getTheme();
  state.glassMode = getGlassMode();
  state.lang = getLang();
  document.documentElement.lang = state.lang;

  // 2. Mount Desktop Shell (defer showing intermediate loading spinner for 80ms so fast
  //    local Rust boots render the final ANOVA table in the very first composite paint)
  let shellMounted = false;
  const ensureShellMounted = () => {
    if (shellMounted) return;
    shellMounted = true;
    mountShell();
    renderRibbonLabels();
    renderHealthPill();
    renderNavTree();
    renderStatusBar();
  };

  const spinnerTimer = setTimeout(() => {
    ensureShellMounted();
    if (!state.design && dom.stageBody) {
      dom.stageBody.innerHTML = `
        <div class="stage-content">
          <div class="glass-card empty-state" style="min-height:320px;">
            <span class="loading-spinner" style="width:28px;height:28px;border-width:3px;"></span>
            <h3 class="empty-state-title">LuminaDOE</h3>
            <p class="text-muted">Connecting to Rust <code>doe_core</code> statistical engine…</p>
          </div>
        </div>
      `;
    }
  }, 80);

  // 3. Await concurrent Rust health check, benchmark sample catalog, launch file & default sample
  const [healthOutcome, samplesRes, launchFile, prefetchedDefault] = await bootFetchPromise;
  clearTimeout(spinnerTimer);
  ensureShellMounted();

  if (!healthOutcome.ok) {
    const err = healthOutcome.error;
    state.health = { offline: true, error: err?.message };
    renderHealthPill();
    renderStatusBar();
    dom.stageBody.innerHTML = `
      <div class="stage-content">
        <div class="alert-critical">
          <span class="alert-icon">✖</span>
          <div class="alert-content">
            <div class="alert-title">${escapeHtml(t('app.offline'))}</div>
            <div class="alert-body">${escapeHtml(err?.message || 'Unable to connect to Rust doe_bridge backend.')}</div>
          </div>
        </div>
      </div>
    `;
    return;
  }

  recordLatency(performance.now() - bootFetchT0);
  state.health = healthOutcome.value;
  state.samples = Array.isArray(samplesRes) ? samplesRes : [];
  renderHealthPill();
  renderStatusBar();

  // 4. If launched via Windows file association (.doex / .dxpx double-click), load that file first!
  try {
    if (launchFile && launchFile.content && launchFile.format) {
      const imp = await api.importText({
        format: launchFile.format,
        content: launchFile.content,
        name: launchFile.filename || 'Opened Project',
      });
      if (imp?.design) {
        await setDesign(imp.design, imp.analyses || null);
        navigate(imp.design.responses?.length ? 'analysis' : 'sheet', {
          responseIdx: 0,
          analysisTab: 'anova',
        });
        toast(`Opened ${launchFile.filename}`, 'good');
        return;
      }
    }
  } catch (err) {
    toast(err?.message || 'Could not open associated project file.', 'warn');
  }

  // 5. Restore auto-saved local draft if present (empty localStorage falls through to default sample)
  if (draft) {
    try {
      const savedAnalyses =
        Array.isArray(draft.analyses) && draft.analyses.length > 0 ? draft.analyses : null;
      await setDesign(draft.design, savedAnalyses);
      const responses = Array.isArray(draft.design.responses) ? draft.design.responses : [];
      if (responses.length > 0) {
        const clampedRespIdx = Math.max(
          0,
          Math.min(responses.length - 1, Number(draft.activeResponseIdx) || 0)
        );
        navigate('analysis', { responseIdx: clampedRespIdx, analysisTab: 'anova' });
      } else {
        navigate('sheet');
      }
      const draftName = draft.design.name ? `: ${draft.design.name}` : '';
      toast(
        state.lang === 'th'
          ? `กู้คืนงานที่แก้ไขค้างไว้โดยอัตโนมัติ${draftName}`
          : `Restored unsaved draft${draftName}`,
        'info'
      );
      return;
    } catch {
      clearAutosaveDraft();
    }
  }

  // 6. Auto-load Montgomery Ex. 11.1 Chemical Process CCD & open directly on Analysis -> R1: Yield -> ANOVA
  try {
    let table;
    let precomputedAnova = null;
    if (prefetchedDefault) {
      if (!prefetchedDefault.ok) {
        throw prefetchedDefault.error;
      }
      table = prefetchedDefault.table;
      precomputedAnova = prefetchedDefault.precomputedAnova;
    } else {
      const t0 = performance.now();
      table = await api.loadSample('montgomery_ccd_chemical');
      recordLatency(performance.now() - t0);
    }
    await setDesign(table);
    if (precomputedAnova) {
      state.anovaCache[0] = precomputedAnova;
    }
    navigate('analysis', { responseIdx: 0, analysisTab: 'anova' });
  } catch (err) {
    toast(err?.message || 'Could not auto-load default sample.', 'warn');
    navigate('wizard');
  }
}

if (document.readyState === 'loading') {
  document.addEventListener('DOMContentLoaded', () => bootstrap());
} else {
  bootstrap();
}

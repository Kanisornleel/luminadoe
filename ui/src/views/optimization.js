/**
 * LuminaDOE — Optimization Studio Views
 * Exports:
 *   - renderNumericalOpt(container, ctx)  : Derringer-Suich Multi-Response Desirability Optimization
 *   - renderGraphicalOpt(container, ctx)  : Graphical Optimization (Overlay / Sweet Spot)
 *
 * Pure ES2022, zero external dependencies.
 */

import api, { copyTableHtml, createLatestRunner, isAbortError } from '../api.js';
import { t, formatNum, formatPct } from '../i18n.js';
import {
  renderContourPlot,
  renderOverlayPlot,
  renderDesirabilityRamps,
  renderDesirabilityBars,
  attachChartToolbar,
} from '../charts/svg2d.js';
import { createSurface3D } from '../charts/webgl3d.js';

// Per-design persisted view states (automatically GC'd when design is replaced)
const numericalStateMap = new WeakMap();
const graphicalStateMap = new WeakMap();

const FACTOR_GOAL_OPTIONS = [
  'InRange',
  'Maximize',
  'Minimize',
  'Target',
  'EqualTo',
  'None',
];

const RESPONSE_GOAL_OPTIONS = [
  'Maximize',
  'Minimize',
  'Target',
  'InRange',
  'None',
];

const COLORMAP_OPTIONS = [
  { value: 'design-expert', labelKey: 'graphs.colormap.designExpert' },
  { value: 'viridis', labelKey: 'graphs.colormap.viridis' },
  { value: 'plasma', labelKey: 'graphs.colormap.plasma' },
  { value: 'thermal', labelKey: 'graphs.colormap.thermal' },
];

/* ==========================================================================
   Shared Helpers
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

function getFactorBounds(f) {
  const low = Number(f?.low ?? f?.kind?.Numeric?.low ?? -1);
  const high = Number(f?.high ?? f?.kind?.Numeric?.high ?? 1);
  return {
    low: Number.isFinite(low) ? low : -1,
    high: Number.isFinite(high) ? high : 1,
  };
}

function getFactorLevels(f) {
  return Array.isArray(f?.levels)
    ? f.levels
    : Array.isArray(f?.kind?.Categoric?.levels)
      ? f.kind.Categoric.levels
      : [];
}

function getNumericFactorIndices(design) {
  const out = [];
  (design?.factors || []).forEach((f, idx) => {
    if (isNumericFactor(f)) out.push(idx);
  });
  return out;
}

function roundNice(val) {
  if (!Number.isFinite(val)) return 0;
  const abs = Math.abs(val);
  if (abs === 0) return 0;
  if (abs >= 100) return Math.round(val * 10) / 10;
  if (abs >= 10) return Math.round(val * 100) / 100;
  return Math.round(val * 1000) / 1000;
}

function getObservedResponseStats(design, respIdx) {
  const vals = [];
  for (const row of design?.rows || []) {
    if (row.ignored) continue;
    const raw = row.responses?.[respIdx];
    if (raw === null || raw === undefined || raw === '') continue;
    const num = Number(raw);
    if (Number.isFinite(num)) vals.push(num);
  }
  if (vals.length === 0) {
    return { count: 0, min: 0, max: 100, mean: 50, hasData: false };
  }
  let min = Infinity;
  let max = -Infinity;
  let sum = 0;
  for (const v of vals) {
    if (v < min) min = v;
    if (v > max) max = v;
    sum += v;
  }
  return {
    count: vals.length,
    min,
    max,
    mean: sum / vals.length,
    hasData: vals.length >= 2,
  };
}

function isMontgomeryCcdSample(design) {
  if (!design) return false;
  const rNames = (design.responses || []).map((r) => String(r.name || '').toLowerCase());
  const has3Classic =
    rNames.length >= 3 &&
    rNames[0].includes('yield') &&
    rNames[1].includes('viscosity') &&
    (rNames[2].includes('molecular') || rNames[2].includes('mw'));
  return has3Classic;
}

function buildFittableConfigs(design, ctx) {
  const configs = [];
  const validIndices = new Set();
  const responses = design?.responses || [];
  for (let i = 0; i < responses.length; i++) {
    const stats = getObservedResponseStats(design, i);
    if (!stats.hasData) continue;
    const cfg = ctx.getAnalysisConfig(i);
    if (cfg) {
      configs.push({ ...cfg, response_index: i });
      validIndices.add(i);
    }
  }
  return { configs, validIndices };
}

function buildDefaultNumericalCriteria(design, smartPreset = true) {
  const factorGoals = (design?.factors || []).map((f, idx) => {
    if (isNumericFactor(f)) {
      const { low, high } = getFactorBounds(f);
      return {
        factor_index: idx,
        goal: 'InRange',
        lower: low,
        upper: high,
        target: roundNice(0.5 * (low + high)),
        weight_low: 1.0,
        weight_high: 1.0,
        importance: 3,
        fixed_categoric: null,
      };
    }
    return {
      factor_index: idx,
      goal: 'InRange',
      lower: 0,
      upper: 0,
      target: 0,
      weight_low: 1.0,
      weight_high: 1.0,
      importance: 3,
      fixed_categoric: null,
    };
  });

  const montgomery = smartPreset && isMontgomeryCcdSample(design);
  const responseGoals = (design?.responses || []).map((r, idx) => {
    const stats = getObservedResponseStats(design, idx);
    let lo = roundNice(stats.min);
    let hi = roundNice(stats.max);
    if (hi <= lo) {
      lo = roundNice(lo - 1);
      hi = roundNice(hi + 1);
    }
    let goal = idx === 0 ? 'Maximize' : 'InRange';
    let target = roundNice(stats.mean);
    let importance = idx === 0 ? 4 : 3;

    if (montgomery) {
      if (idx === 0) {
        // Yield: Maximize
        goal = 'Maximize';
        lo = roundNice(Math.min(75.0, stats.min));
        hi = roundNice(Math.max(80.5, stats.max));
        importance = 5;
      } else if (idx === 1) {
        // Viscosity: In Range [62, 68]
        goal = 'InRange';
        lo = 62.0;
        hi = 68.0;
        target = 65.0;
        importance = 3;
      } else if (idx === 2) {
        // Molecular Weight <= 3400
        goal = 'InRange';
        lo = roundNice(Math.min(3000.0, stats.min));
        hi = 3400.0;
        target = 3200.0;
        importance = 3;
      }
    }

    return {
      response_index: idx,
      goal,
      lower: lo,
      upper: hi,
      target,
      weight_low: 1.0,
      weight_high: 1.0,
      importance,
    };
  });

  return { factorGoals, responseGoals };
}

function buildDefaultOverlayCriteria(design) {
  const montgomery = isMontgomeryCcdSample(design);
  return (design?.responses || []).map((r, idx) => {
    const stats = getObservedResponseStats(design, idx);
    const span = Math.max(0, stats.max - stats.min);

    if (montgomery) {
      if (idx === 0) {
        return { response_index: idx, enabled: true, lower: 78.5, upper: null };
      }
      if (idx === 1) {
        return { response_index: idx, enabled: true, lower: 62.0, upper: 68.0 };
      }
      if (idx === 2) {
        return { response_index: idx, enabled: true, lower: null, upper: 3400.0 };
      }
    }

    if (!stats.hasData || span < 1e-12) {
      return { response_index: idx, enabled: idx === 0, lower: null, upper: null };
    }

    if (idx === 0) {
      return {
        response_index: idx,
        enabled: true,
        lower: roundNice(stats.min + 0.45 * span),
        upper: null,
      };
    }
    return {
      response_index: idx,
      enabled: true,
      lower: roundNice(stats.min + 0.15 * span),
      upper: roundNice(stats.max - 0.15 * span),
    };
  });
}

function getNumericalViewState(design) {
  let st = numericalStateMap.get(design);
  const numIdx = getNumericFactorIndices(design);
  if (!st) {
    const defaults = buildDefaultNumericalCriteria(design, true);
    st = {
      factorGoals: defaults.factorGoals,
      responseGoals: defaults.responseGoals,
      numStarts: 40,
      maxSolutions: 20,
      result: null,
      selectedSolIdx: 0,
      activeTab: 'solutions', // 'solutions' | 'ramps' | 'bars' | 'contour' | 'surface3d'
      factorX: numIdx[0] ?? 0,
      factorY: numIdx[1] ?? (numIdx[0] ?? 0),
      colormap: 'design-expert',
      gridRes: 35,
      showFloorContours: true,
      showWireframe: true,
      lastDesirabilityGrid: null,
      lastConfigRespIndices: [],
    };
    numericalStateMap.set(design, st);
  } else {
    // Reconcile if factors or responses were edited in Design Sheet/Summary
    const defaults = buildDefaultNumericalCriteria(design, false);
    if (st.factorGoals.length !== design.factors.length) {
      st.factorGoals = defaults.factorGoals;
    }
    if (st.responseGoals.length !== design.responses.length) {
      st.responseGoals = defaults.responseGoals;
    }
    if (numIdx.length >= 2) {
      if (!numIdx.includes(st.factorX)) st.factorX = numIdx[0];
      if (!numIdx.includes(st.factorY) || st.factorY === st.factorX) {
        st.factorY = numIdx.find((i) => i !== st.factorX) ?? numIdx[0];
      }
    }
  }
  return st;
}

function getGraphicalViewState(design) {
  let st = graphicalStateMap.get(design);
  const numIdx = getNumericFactorIndices(design);
  if (!st) {
    st = {
      criteria: buildDefaultOverlayCriteria(design),
      factorX: numIdx[0] ?? 0,
      factorY: numIdx[1] ?? (numIdx[0] ?? 0),
      resolution: 41,
      showOptimalStar: true,
      lastOverlay: null,
      lastSentCriteria: [],
      lastClickedPoint: null,
    };
    graphicalStateMap.set(design, st);
  } else {
    if (st.criteria.length !== design.responses.length) {
      st.criteria = buildDefaultOverlayCriteria(design);
    }
    if (numIdx.length >= 2) {
      if (!numIdx.includes(st.factorX)) st.factorX = numIdx[0];
      if (!numIdx.includes(st.factorY) || st.factorY === st.factorX) {
        st.factorY = numIdx.find((i) => i !== st.factorX) ?? numIdx[0];
      }
    }
  }
  return st;
}

function serializeGoalForApi(g, isFactor, factorDef) {
  const base = isFactor
    ? { factor_index: g.factor_index }
    : { response_index: g.response_index };

  if (isFactor && !isNumericFactor(factorDef)) {
    return {
      ...base,
      goal: g.fixed_categoric ? 'InRange' : g.goal === 'None' ? 'None' : 'InRange',
      lower: 0,
      upper: 0,
      weight_low: 1.0,
      weight_high: 1.0,
      importance: Math.max(1, Math.min(5, Math.round(Number(g.importance) || 3))),
      fixed_categoric: g.fixed_categoric || null,
    };
  }

  const wLow = Math.max(0.1, Math.min(10, Number(g.weight_low) || 1.0));
  const wHigh = Math.max(0.1, Math.min(10, Number(g.weight_high) || 1.0));
  const imp = Math.max(1, Math.min(5, Math.round(Number(g.importance) || 3)));
  const lower = Number(g.lower);
  const upper = Number(g.upper);
  const target = Number(g.target);

  const payload = {
    ...base,
    goal: g.goal,
    lower: Number.isFinite(lower) ? lower : 0,
    upper: Number.isFinite(upper) ? upper : 1,
    weight_low: wLow,
    weight_high: wHigh,
    importance: imp,
  };

  if (g.goal === 'Target' || g.goal === 'EqualTo') {
    payload.target = Number.isFinite(target) ? target : 0.5 * (payload.lower + payload.upper);
  }
  if (isFactor) {
    payload.fixed_categoric = null;
  }
  return payload;
}

function formatGoalForRamps(g) {
  let goalObj = g.goal;
  if (g.goal === 'Target') {
    goalObj = { type: 'Target', target: Number(g.target) };
  } else if (g.goal === 'EqualTo') {
    goalObj = { type: 'EqualTo', value: Number(g.target) };
  }
  return {
    ...g,
    goal: goalObj,
  };
}

function validateCriteriaBeforeSolve(st, design, validRespIndices) {
  for (let i = 0; i < st.factorGoals.length; i++) {
    const g = st.factorGoals[i];
    const f = design.factors[i];
    if (!isNumericFactor(f) || g.goal === 'None') continue;
    const lo = Number(g.lower);
    const hi = Number(g.upper);
    const tgt = Number(g.target);
    if (g.goal === 'EqualTo') {
      if (!Number.isFinite(tgt)) {
        return `Factor ${f.id} (${f.name}): Equal-to value must be a valid number.`;
      }
      continue;
    }
    if (!Number.isFinite(lo) || !Number.isFinite(hi) || lo > hi) {
      return `Factor ${f.id} (${f.name}): Lower limit must be ≤ Upper limit.`;
    }
    if (g.goal === 'Target' && (!Number.isFinite(tgt) || tgt < lo || tgt > hi)) {
      return `Factor ${f.id} (${f.name}): Target must lie within [${lo}, ${hi}].`;
    }
  }

  let activeRespGoals = 0;
  for (let j = 0; j < st.responseGoals.length; j++) {
    if (!validRespIndices.has(j)) continue;
    const g = st.responseGoals[j];
    const r = design.responses[j];
    if (g.goal === 'None') continue;
    activeRespGoals += 1;
    const lo = Number(g.lower);
    const hi = Number(g.upper);
    const tgt = Number(g.target);
    if (!Number.isFinite(lo) || !Number.isFinite(hi) || lo > hi) {
      return `Response ${r.id} (${r.name}): Lower limit must be ≤ Upper limit.`;
    }
    if (g.goal === 'Target' && (!Number.isFinite(tgt) || tgt < lo || tgt > hi)) {
      return `Response ${r.id} (${r.name}): Target must lie within [${lo}, ${hi}].`;
    }
  }

  if (activeRespGoals === 0) {
    return 'Select an optimization goal (Maximize, Minimize, Target, or In Range) for at least one response with data.';
  }
  return null;
}

function importanceGlyph(level) {
  const n = Math.max(1, Math.min(5, Number(level) || 3));
  return '+'.repeat(n);
}

function desirabilityBadgeClass(d) {
  if (!Number.isFinite(d)) return 'badge-neutral';
  if (d >= 0.75) return 'badge-good';
  if (d >= 0.45) return 'badge-warn';
  return 'badge-critical';
}

/* ==========================================================================
   1. Numerical Optimization View (Derringer-Suich Desirability)
   ========================================================================== */

export function renderNumericalOpt(container, ctx) {
  const { state } = ctx;
  const design = state.design;

  if (!design || !design.factors?.length || !design.responses?.length) {
    container.innerHTML = `
      <div class="stage-content">
        <div class="glass-card empty-state">
          <h3 class="empty-state-title">${escapeHtml(t('opt.numericalTitle'))}</h3>
          <p>${escapeHtml(t('app.noDesign'))}</p>
          <button type="button" class="glass-btn-primary" data-action="go-wizard">${escapeHtml(t('ribbon.newDesign'))}</button>
        </div>
      </div>
    `;
    container.querySelector('[data-action="go-wizard"]')?.addEventListener('click', () => ctx.navigate('wizard'));
    return () => {};
  }

  const st = getNumericalViewState(design);
  const numFactorIndices = getNumericFactorIndices(design);
  let destroyed = false;
  let surface3dHandle = null;
  let surface3dPairKey = null;
  let heldDebounceTimer = null;
  let gridRequestSeq = 0;
  let solveInFlight = false;

  const destroy3D = () => {
    if (surface3dHandle) {
      try {
        surface3dHandle.destroy();
      } catch {
        // ignore cleanup error
      }
      surface3dHandle = null;
    }
    surface3dPairKey = null;
  };

  const syncAxisRoles = () => {
    if (typeof ctx.setAxisRoles === 'function') {
      if ((st.activeTab === 'contour' || st.activeTab === 'surface3d') && numFactorIndices.length >= 2) {
        ctx.setAxisRoles({ [st.factorX]: 'X', [st.factorY]: 'Y' });
      } else {
        ctx.setAxisRoles({});
      }
    }
  };

  // Build main view layout
  container.innerHTML = `
    <div class="stage-content" data-view="numerical-opt">
      <div class="view-header">
        <div>
          <h1 class="view-title">${escapeHtml(t('opt.numericalTitle'))}</h1>
          <p class="view-subtitle">${escapeHtml(t('opt.numericalSubtitle'))}</p>
        </div>
        <div class="view-actions">
          <button type="button" class="glass-btn" id="numopt-smart-btn" title="Auto-fill textbook / smart desirability goals">
            ✨ ${state.lang === 'th' ? 'เติมเป้าหมายอัจฉริยะ' : 'Auto-Fill Smart Goals'}
          </button>
          <button type="button" class="glass-btn" id="numopt-reset-btn">
            ↺ ${escapeHtml(t('common.reset'))}
          </button>
          <label class="glass-pill" style="gap:6px;padding:3px 10px;">
            <span class="text-xs text-muted">${state.lang === 'th' ? 'จุดเริ่มต้น' : 'Starts'}</span>
            <select id="numopt-starts" class="glass-select sm" style="width:auto;min-height:22px;padding:1px 22px 1px 6px;">
              <option value="20" ${st.numStarts === 20 ? 'selected' : ''}>20</option>
              <option value="40" ${st.numStarts === 40 ? 'selected' : ''}>40</option>
              <option value="80" ${st.numStarts === 80 ? 'selected' : ''}>80</option>
            </select>
          </label>
          <button type="button" class="glass-btn-primary" id="numopt-solve-btn">
            ▶ ${escapeHtml(t('opt.solve'))}
          </button>
        </div>
      </div>

      <!-- Criteria Editor Table -->
      <section class="scientific-surface">
        <div class="scientific-surface-header">
          <h2 class="scientific-surface-title">
            ${escapeHtml(t('opt.criteria'))}
            <span class="glass-badge badge-info">${design.factors.length} ${escapeHtml(t('common.factor'))} · ${design.responses.length} ${escapeHtml(t('common.response'))}</span>
          </h2>
          <span class="text-xs text-muted" title="${escapeHtml(t('tooltip.desirability'))}">
            D = (∏ dᵢ^rᵢ)^(1 / ∑ rᵢ)
          </span>
        </div>
        <div class="stat-table-wrap">
          <table class="stat-table" id="numopt-criteria-table">
            <thead>
              <tr>
                <th>${escapeHtml(t('opt.name'))}</th>
                <th style="min-width:118px;">${escapeHtml(t('opt.goal'))}</th>
                <th style="min-width:74px;">${escapeHtml(t('opt.lowerLimit'))}</th>
                <th style="min-width:74px;">${escapeHtml(t('opt.upperLimit'))}</th>
                <th style="min-width:74px;">${escapeHtml(t('opt.target'))}</th>
                <th style="min-width:60px;">${escapeHtml(t('opt.lowerWeight'))}</th>
                <th style="min-width:60px;">${escapeHtml(t('opt.upperWeight'))}</th>
                <th style="min-width:86px;">${escapeHtml(t('opt.importance'))}</th>
              </tr>
            </thead>
            <tbody id="numopt-criteria-body"></tbody>
          </table>
        </div>
      </section>

      <!-- Results Area -->
      <div id="numopt-results-region" class="flex-col gap-3"></div>
    </div>
  `;

  const criteriaBody = container.querySelector('#numopt-criteria-body');
  const resultsRegion = container.querySelector('#numopt-results-region');
  const solveBtn = container.querySelector('#numopt-solve-btn');
  const smartBtn = container.querySelector('#numopt-smart-btn');
  const resetBtn = container.querySelector('#numopt-reset-btn');
  const startsSelect = container.querySelector('#numopt-starts');

  function renderCriteriaRows() {
    const rowsHtml = [];

    // Factor rows
    design.factors.forEach((f, idx) => {
      const g = st.factorGoals[idx];
      const isNum = isNumericFactor(f);
      const isTargetLike = g.goal === 'Target' || g.goal === 'EqualTo';
      const isDisabled = g.goal === 'None';
      const isEqualOnly = g.goal === 'EqualTo';
      const unitsBadge = f.units ? `<span class="text-xs text-muted">(${escapeHtml(f.units)})</span>` : '';

      if (isNum) {
        const goalOpts = FACTOR_GOAL_OPTIONS.map(
          (k) => `<option value="${k}" ${g.goal === k ? 'selected' : ''}>${escapeHtml(t(`opt.goal.${k}`))}</option>`
        ).join('');
        const impOpts = [1, 2, 3, 4, 5]
          .map((v) => `<option value="${v}" ${Number(g.importance) === v ? 'selected' : ''}>${v} (${importanceGlyph(v)})</option>`)
          .join('');

        rowsHtml.push(`
          <tr data-kind="factor" data-idx="${idx}" style="${isDisabled ? 'opacity:0.55;' : ''}">
            <td>
              <div class="flex items-center gap-2">
                <span class="factor-control-code">${escapeHtml(f.id)}</span>
                <strong>${escapeHtml(f.name)}</strong> ${unitsBadge}
              </div>
            </td>
            <td>
              <select class="glass-select sm" data-field="goal">${goalOpts}</select>
            </td>
            <td>
              <input type="number" step="any" class="glass-input sm num" data-field="lower"
                value="${Number.isFinite(Number(g.lower)) ? g.lower : ''}"
                ${isDisabled || isEqualOnly ? 'disabled' : ''} />
            </td>
            <td>
              <input type="number" step="any" class="glass-input sm num" data-field="upper"
                value="${Number.isFinite(Number(g.upper)) ? g.upper : ''}"
                ${isDisabled || isEqualOnly ? 'disabled' : ''} />
            </td>
            <td>
              <input type="number" step="any" class="glass-input sm num" data-field="target"
                value="${isTargetLike && Number.isFinite(Number(g.target)) ? g.target : ''}"
                placeholder="${isTargetLike ? 'value' : '—'}"
                ${isTargetLike ? '' : 'disabled'} />
            </td>
            <td>
              <input type="number" step="0.1" min="0.1" max="10" class="glass-input sm num" data-field="weight_low"
                value="${g.weight_low}" ${isDisabled ? 'disabled' : ''} />
            </td>
            <td>
              <input type="number" step="0.1" min="0.1" max="10" class="glass-input sm num" data-field="weight_high"
                value="${g.weight_high}" ${isDisabled ? 'disabled' : ''} />
            </td>
            <td>
              <select class="glass-select sm" data-field="importance" ${isDisabled ? 'disabled' : ''}>${impOpts}</select>
            </td>
          </tr>
        `);
      } else {
        const levels = getFactorLevels(f);
        const lvlOpts = [
          `<option value="" ${!g.fixed_categoric ? 'selected' : ''}>${state.lang === 'th' ? 'ทุกระดับ (In Range)' : 'Any Level (In Range)'}</option>`,
          ...levels.map(
            (lv) =>
              `<option value="${escapeHtml(lv)}" ${g.fixed_categoric === lv ? 'selected' : ''}>${state.lang === 'th' ? 'ล็อกที่' : 'Fixed:'} ${escapeHtml(lv)}</option>`
          ),
        ].join('');

        rowsHtml.push(`
          <tr data-kind="factor" data-idx="${idx}">
            <td>
              <div class="flex items-center gap-2">
                <span class="factor-control-code" style="background:var(--accent-violet-soft);color:var(--accent-violet);">${escapeHtml(f.id)}</span>
                <strong>${escapeHtml(f.name)}</strong> ${unitsBadge}
              </div>
            </td>
            <td>
              <span class="glass-badge badge-violet">${escapeHtml(t('wizard.categoric'))}</span>
            </td>
            <td colspan="3">
              <select class="glass-select sm" data-field="fixed_categoric">${lvlOpts}</select>
            </td>
            <td class="text-center text-muted">—</td>
            <td class="text-center text-muted">—</td>
            <td class="text-center text-muted">—</td>
          </tr>
        `);
      }
    });

    // Response rows
    design.responses.forEach((r, idx) => {
      const g = st.responseGoals[idx];
      const stats = getObservedResponseStats(design, idx);
      const isTarget = g.goal === 'Target';
      const isDisabled = g.goal === 'None' || !stats.hasData;
      const unitsBadge = r.units ? `<span class="text-xs text-muted">(${escapeHtml(r.units)})</span>` : '';
      const rangeHint = stats.hasData
        ? `<div class="form-hint">obs: [${formatNum(stats.min, 2)}, ${formatNum(stats.max, 2)}]</div>`
        : `<div class="form-hint" style="color:var(--accent-amber);">No data</div>`;

      const goalOpts = RESPONSE_GOAL_OPTIONS.map(
        (k) => `<option value="${k}" ${g.goal === k ? 'selected' : ''}>${escapeHtml(t(`opt.goal.${k}`))}</option>`
      ).join('');
      const impOpts = [1, 2, 3, 4, 5]
        .map((v) => `<option value="${v}" ${Number(g.importance) === v ? 'selected' : ''}>${v} (${importanceGlyph(v)})</option>`)
        .join('');

      rowsHtml.push(`
        <tr data-kind="response" data-idx="${idx}" style="${isDisabled ? 'opacity:0.55;' : ''}">
          <td>
            <div class="flex items-center gap-2">
              <span class="factor-control-code" style="background:var(--accent-emerald-soft);color:var(--accent-emerald);">${escapeHtml(r.id)}</span>
              <div>
                <strong>${escapeHtml(r.name)}</strong> ${unitsBadge}
                ${rangeHint}
              </div>
            </div>
          </td>
          <td>
            <select class="glass-select sm" data-field="goal" ${!stats.hasData ? 'disabled' : ''}>${goalOpts}</select>
          </td>
          <td>
            <input type="number" step="any" class="glass-input sm num" data-field="lower"
              value="${Number.isFinite(Number(g.lower)) ? g.lower : ''}"
              ${isDisabled ? 'disabled' : ''} />
          </td>
          <td>
            <input type="number" step="any" class="glass-input sm num" data-field="upper"
              value="${Number.isFinite(Number(g.upper)) ? g.upper : ''}"
              ${isDisabled ? 'disabled' : ''} />
          </td>
          <td>
            <input type="number" step="any" class="glass-input sm num" data-field="target"
              value="${isTarget && Number.isFinite(Number(g.target)) ? g.target : ''}"
              placeholder="${isTarget ? 'target' : '—'}"
              ${isTarget && stats.hasData ? '' : 'disabled'} />
          </td>
          <td>
            <input type="number" step="0.1" min="0.1" max="10" class="glass-input sm num" data-field="weight_low"
              value="${g.weight_low}" ${isDisabled ? 'disabled' : ''} />
          </td>
          <td>
            <input type="number" step="0.1" min="0.1" max="10" class="glass-input sm num" data-field="weight_high"
              value="${g.weight_high}" ${isDisabled ? 'disabled' : ''} />
          </td>
          <td>
            <select class="glass-select sm" data-field="importance" ${isDisabled ? 'disabled' : ''}>${impOpts}</select>
          </td>
        </tr>
      `);
    });

    criteriaBody.innerHTML = rowsHtml.join('');
  }

  criteriaBody.addEventListener('change', (ev) => {
    const target = ev.target;
    const tr = target.closest('tr[data-kind]');
    if (!tr) return;
    const kind = tr.dataset.kind;
    const idx = Number(tr.dataset.idx);
    const field = target.dataset.field;
    const item = kind === 'factor' ? st.factorGoals[idx] : st.responseGoals[idx];
    if (!item) return;

    if (field === 'goal') {
      item.goal = target.value;
      if ((item.goal === 'Target' || item.goal === 'EqualTo') && !Number.isFinite(Number(item.target))) {
        item.target = roundNice(0.5 * (Number(item.lower) + Number(item.upper)));
      }
      renderCriteriaRows();
    } else if (field === 'fixed_categoric') {
      item.fixed_categoric = target.value || null;
    } else if (field === 'importance') {
      item.importance = Math.max(1, Math.min(5, Number(target.value) || 3));
    } else if (field === 'weight_low' || field === 'weight_high') {
      const v = Number(target.value);
      item[field] = Number.isFinite(v) ? Math.max(0.1, Math.min(10, v)) : 1.0;
      target.value = String(item[field]);
    } else {
      const v = Number(target.value);
      if (Number.isFinite(v)) item[field] = v;
    }
  });

  startsSelect.addEventListener('change', () => {
    st.numStarts = Number(startsSelect.value) || 40;
  });

  smartBtn.addEventListener('click', () => {
    const defaults = buildDefaultNumericalCriteria(design, true);
    st.factorGoals = defaults.factorGoals;
    st.responseGoals = defaults.responseGoals;
    renderCriteriaRows();
    ctx.toast(
      isMontgomeryCcdSample(design)
        ? 'Loaded Montgomery CCD textbook goals: Max Yield, Viscosity ∈ [62, 68], MW ≤ 3400.'
        : 'Smart desirability goals filled from design & observed response ranges.',
      'info'
    );
  });

  resetBtn.addEventListener('click', () => {
    const defaults = buildDefaultNumericalCriteria(design, false);
    st.factorGoals = defaults.factorGoals;
    st.responseGoals = defaults.responseGoals;
    renderCriteriaRows();
    ctx.toast('Criteria reset to design bounds.', 'info');
  });

  function buildOptimizationPayloads() {
    const { configs, validIndices } = buildFittableConfigs(design, ctx);
    const factor_goals = st.factorGoals.map((g, i) => serializeGoalForApi(g, true, design.factors[i]));
    const response_goals = st.responseGoals
      .filter((g) => validIndices.has(g.response_index))
      .map((g) => serializeGoalForApi(g, false, null));
    return { configs, validIndices, factor_goals, response_goals };
  }

  async function runOptimization() {
    if (solveInFlight || destroyed) return;
    const { configs, validIndices, factor_goals, response_goals } = buildOptimizationPayloads();
    if (configs.length === 0) {
      ctx.toast('No responses have sufficient experimental data to fit a model.', 'warn');
      return;
    }
    const errMsg = validateCriteriaBeforeSolve(st, design, validIndices);
    if (errMsg) {
      ctx.toast(errMsg, 'warn');
      return;
    }

    solveInFlight = true;
    solveBtn.disabled = true;
    solveBtn.innerHTML = `<span class="loading-spinner" style="width:14px;height:14px;border-width:2px;"></span> ${escapeHtml(t('common.loading'))}`;

    try {
      const t0 = performance.now();
      const result = await api.numericalOptimization({
        table: design,
        configs,
        factor_goals,
        response_goals,
        num_starts: st.numStarts,
        max_solutions: st.maxSolutions,
      });
      if (typeof ctx.recordLatency === 'function') {
        ctx.recordLatency(performance.now() - t0);
      }
      if (destroyed) return;

      st.result = result;
      st.selectedSolIdx = 0;
      st.lastDesirabilityGrid = null;
      st.lastConfigRespIndices = configs.map((c) => c.response_index);

      const sols = Array.isArray(result?.solutions) ? result.solutions : [];
      ctx.setLastOptSolutions(sols);

      if (sols.length > 0) {
        ctx.toast(
          `Found ${sols.length} optimal solution${sols.length > 1 ? 's' : ''} (Best D = ${formatNum(sols[0].overall_desirability, 4)}).`,
          'good'
        );
      } else {
        ctx.toast(t('opt.noSolutions'), 'warn');
      }

      renderResults();
    } catch (err) {
      if (!destroyed) {
        ctx.toast(err.message || 'Numerical optimization failed.', 'error');
      }
    } finally {
      solveInFlight = false;
      if (!destroyed) {
        solveBtn.disabled = false;
        solveBtn.innerHTML = `▶ ${escapeHtml(t('opt.solve'))}`;
      }
    }
  }

  solveBtn.addEventListener('click', () => runOptimization());

  function applySolutionToFactors(sol, nextNode = null) {
    if (!sol || !Array.isArray(sol.factor_values)) return;
    ctx.setHeldValues(sol.factor_values);
    if (nextNode) {
      ctx.navigate(nextNode);
    } else {
      ctx.toast(
        `Applied Solution #${sol.rank} (D = ${formatNum(sol.overall_desirability, 3)}) to Factors Tool.`,
        'good'
      );
    }
  }

  const desirabilityGridRunner = createLatestRunner(async ({ tabHost, mode, preserveCamera }, signal) => {
    if (destroyed || signal?.aborted || st.activeTab !== mode) return;
    if (numFactorIndices.length < 2) {
      tabHost.innerHTML = `
        <div class="glass-card empty-state">
          <h3 class="empty-state-title">${mode === 'contour' ? escapeHtml(t('opt.contour')) : escapeHtml(t('opt.surface3d'))}</h3>
          <p>At least 2 numeric factors are required to plot a 2D/3D Desirability surface.</p>
        </div>
      `;
      return;
    }

    const { configs, validIndices, factor_goals, response_goals } = buildOptimizationPayloads();
    if (configs.length === 0) return;
    const errMsg = validateCriteriaBeforeSolve(st, design, validIndices);
    if (errMsg) {
      tabHost.innerHTML = `<div class="alert-warning"><span class="alert-icon">⚠</span><div class="alert-body">${escapeHtml(errMsg)}</div></div>`;
      return;
    }

    const mySeq = ++gridRequestSeq;

    const chartHost = tabHost.querySelector('#numopt-grid-chart-host');
    const peakBadge = tabHost.querySelector('#numopt-grid-peak-badge');
    if (chartHost && !preserveCamera) {
      chartHost.innerHTML = `<div class="empty-state"><span class="loading-spinner"></span><span>${escapeHtml(t('common.loading'))}</span></div>`;
    }

    try {
      const t0 = performance.now();
      const grid = await api.desirabilityGrid(
        {
          table: design,
          configs,
          factor_goals,
          response_goals,
          factor_x: st.factorX,
          factor_y: st.factorY,
          held_values: ctx.state.heldValues,
          res_x: st.gridRes,
          res_y: st.gridRes,
        },
        { signal }
      );
      if (typeof ctx.recordLatency === 'function') {
        ctx.recordLatency(performance.now() - t0);
      }
      if (destroyed || signal?.aborted || mySeq !== gridRequestSeq || st.activeTab !== mode) return;

      st.lastDesirabilityGrid = grid;

      if (peakBadge) {
        peakBadge.textContent = `Grid Peak D = ${formatNum(grid.d_max, 4)} @ (${formatNum(grid.best_x, 2)}, ${formatNum(grid.best_y, 2)})`;
        peakBadge.className = `glass-badge ${desirabilityBadgeClass(grid.d_max)}`;
      }

      if (!chartHost) return;

      if (mode === 'contour') {
        destroy3D();
        const svg = renderContourPlot(chartHost, grid, {
          colormap: st.colormap,
          theme: ctx.state.theme,
          title: `Desirability (D) — ${grid.factor_x_id}: ${grid.factor_x_name} vs ${grid.factor_y_id}: ${grid.factor_y_name}`,
          subtitle: `Grid Peak D = ${formatNum(grid.d_max, 4)} • Click anywhere on contour to inspect desirability`,
          onClickPoint: (x, y, z) => {
            ctx.toast(
              `${grid.factor_x_id}=${formatNum(x, 3)}, ${grid.factor_y_id}=${formatNum(y, 3)} → D = ${formatNum(z, 4)}`,
              'info'
            );
          },
        });
        attachChartToolbar(chartHost, svg, 'luminadoe_desirability_contour');
      } else {
        const pairKey = `${st.factorX}:${st.factorY}`;
        const mapped3d = {
          x_values: grid.x_values,
          y_values: grid.y_values,
          z_grid: grid.d_grid,
          factor_x_name: `${grid.factor_x_id}: ${grid.factor_x_name}`,
          factor_x_units: grid.factor_x_units,
          factor_y_name: `${grid.factor_y_id}: ${grid.factor_y_name}`,
          factor_y_units: grid.factor_y_units,
          zLabel: 'Desirability (D)',
          design_points: [],
        };

        if (surface3dHandle && preserveCamera && surface3dPairKey === pairKey) {
          surface3dHandle.update(mapped3d, {
            colormap: st.colormap,
            theme: ctx.state.theme,
            showFloorContours: st.showFloorContours,
            showWireframe: st.showWireframe,
            showDesignPoints: false,
          });
        } else {
          destroy3D();
          chartHost.innerHTML = '';
          surface3dHandle = createSurface3D(chartHost, mapped3d, {
            colormap: st.colormap,
            theme: ctx.state.theme,
            showFloorContours: st.showFloorContours,
            showWireframe: st.showWireframe,
            showDesignPoints: false,
          });
          surface3dPairKey = pairKey;
        }
      }
    } catch (err) {
      if (isAbortError(err) || signal?.aborted) return;
      if (!destroyed && mySeq === gridRequestSeq && st.activeTab === mode && chartHost) {
        chartHost.innerHTML = `<div class="alert-critical"><span class="alert-icon">✖</span><div class="alert-body">${escapeHtml(err.message || 'Failed to compute desirability grid')}</div></div>`;
      }
    }
  });

  function loadAndRenderDesirabilityGrid(tabHost, mode, preserveCamera = false) {
    if (destroyed) return;
    desirabilityGridRunner({ tabHost, mode, preserveCamera });
  }

  function renderGridTabShell(tabHost, mode) {
    if (numFactorIndices.length < 2) {
      tabHost.innerHTML = `
        <div class="glass-card empty-state">
          <h3 class="empty-state-title">${mode === 'contour' ? escapeHtml(t('opt.contour')) : escapeHtml(t('opt.surface3d'))}</h3>
          <p>At least 2 numeric factors are required to plot a 2D/3D Desirability surface.</p>
        </div>
      `;
      return;
    }

    const factorOpts = (selectedIdx) =>
      numFactorIndices
        .map((fi) => {
          const f = design.factors[fi];
          return `<option value="${fi}" ${fi === selectedIdx ? 'selected' : ''}>${escapeHtml(f.id)}: ${escapeHtml(f.name)}</option>`;
        })
        .join('');

    const cmapOpts = COLORMAP_OPTIONS.map(
      (c) => `<option value="${c.value}" ${st.colormap === c.value ? 'selected' : ''}>${escapeHtml(t(c.labelKey))}</option>`
    ).join('');

    const extra3dControls =
      mode === 'surface3d'
        ? `
          <label class="flex items-center gap-1 text-xs" style="cursor:pointer;">
            <input type="checkbox" id="numopt-3d-floor" ${st.showFloorContours ? 'checked' : ''} />
            ${escapeHtml(t('graphs.showFloor'))}
          </label>
          <label class="flex items-center gap-1 text-xs" style="cursor:pointer;">
            <input type="checkbox" id="numopt-3d-wire" ${st.showWireframe ? 'checked' : ''} />
            ${escapeHtml(t('graphs.showWireframe'))}
          </label>
          <button type="button" class="glass-btn glass-btn-sm" id="numopt-3d-png300">${escapeHtml(t('export.png300'))}</button>
          <button type="button" class="glass-btn glass-btn-sm" id="numopt-3d-png600">${escapeHtml(t('export.png600'))}</button>
        `
        : '';

    tabHost.innerHTML = `
      <div class="chart-frame">
        <div class="chart-header">
          <div class="chart-title-group">
            <h3 class="chart-title">
              ${mode === 'contour' ? escapeHtml(t('opt.contour')) : escapeHtml(t('opt.surface3d'))}
            </h3>
            <span class="chart-subtitle">
              ${state.lang === 'th' ? 'อัปเดตเรียลไทม์เมื่อเลื่อนปัจจัยใน Factors Tool' : 'Updates live as held factors move in the Factors Tool dock'}
            </span>
          </div>
          <div class="chart-toolbar">
            <span class="glass-badge badge-info" id="numopt-grid-peak-badge">Computing...</span>
            <label class="flex items-center gap-1 text-xs">
              <span class="text-muted">${escapeHtml(t('graphs.xAxis'))}</span>
              <select class="glass-select sm" id="numopt-axis-x" style="width:auto;">${factorOpts(st.factorX)}</select>
            </label>
            <label class="flex items-center gap-1 text-xs">
              <span class="text-muted">${escapeHtml(t('graphs.yAxis'))}</span>
              <select class="glass-select sm" id="numopt-axis-y" style="width:auto;">${factorOpts(st.factorY)}</select>
            </label>
            <label class="flex items-center gap-1 text-xs">
              <span class="text-muted">${escapeHtml(t('graphs.colormap'))}</span>
              <select class="glass-select sm" id="numopt-cmap" style="width:auto;">${cmapOpts}</select>
            </label>
            ${extra3dControls}
          </div>
        </div>
        <div id="numopt-grid-chart-host" class="${mode === 'surface3d' ? 'chart-3d-host' : 'chart-svg-host'}" style="${mode === 'surface3d' ? 'height:490px;' : ''}"></div>
      </div>
    `;

    const selX = tabHost.querySelector('#numopt-axis-x');
    const selY = tabHost.querySelector('#numopt-axis-y');
    const selCmap = tabHost.querySelector('#numopt-cmap');

    selX?.addEventListener('change', () => {
      const nextX = Number(selX.value);
      if (nextX === st.factorY) {
        st.factorY = st.factorX;
        if (selY) selY.value = String(st.factorY);
      }
      st.factorX = nextX;
      syncAxisRoles();
      loadAndRenderDesirabilityGrid(tabHost, mode, false);
    });

    selY?.addEventListener('change', () => {
      const nextY = Number(selY.value);
      if (nextY === st.factorX) {
        st.factorX = st.factorY;
        if (selX) selX.value = String(st.factorX);
      }
      st.factorY = nextY;
      syncAxisRoles();
      loadAndRenderDesirabilityGrid(tabHost, mode, false);
    });

    selCmap?.addEventListener('change', () => {
      st.colormap = selCmap.value;
      if (mode === 'surface3d' && surface3dHandle) {
        surface3dHandle.setColormap(st.colormap);
      } else {
        loadAndRenderDesirabilityGrid(tabHost, mode, false);
      }
    });

    if (mode === 'surface3d') {
      tabHost.querySelector('#numopt-3d-floor')?.addEventListener('change', (e) => {
        st.showFloorContours = e.target.checked;
        surface3dHandle?.setOptions({ showFloorContours: st.showFloorContours });
      });
      tabHost.querySelector('#numopt-3d-wire')?.addEventListener('change', (e) => {
        st.showWireframe = e.target.checked;
        surface3dHandle?.setOptions({ showWireframe: st.showWireframe });
      });
      tabHost.querySelector('#numopt-3d-png300')?.addEventListener('click', () => {
        surface3dHandle?.exportPng('luminadoe_desirability_3d_300dpi.png', 300);
      });
      tabHost.querySelector('#numopt-3d-png600')?.addEventListener('click', () => {
        surface3dHandle?.exportPng('luminadoe_desirability_3d_600dpi.png', 600);
      });
    }

    loadAndRenderDesirabilityGrid(tabHost, mode, false);
  }

  function renderResults() {
    desirabilityGridRunner.cancel();
    destroy3D();
    syncAxisRoles();

    if (!st.result) {
      resultsRegion.innerHTML = `
        <div class="glass-card empty-state" style="padding:28px 20px;">
          <h3 class="empty-state-title">${state.lang === 'th' ? 'พร้อมคำนวณหาสภาวะเหมาะสมที่สุด' : 'Ready to Optimize Multiple Responses'}</h3>
          <p class="text-muted" style="max-width:560px;margin:0;">
            ${state.lang === 'th'
              ? 'ปรับเป้าหมายและช่วงขอบเขตของแต่ละปัจจัยและผลตอบสนองด้านบน แล้วกดปุ่ม "คำนวณหาสภาวะเหมาะสม" เพื่อค้นหาจุดที่ค่า Desirability รวม (D) สูงสุด'
              : 'Review factor and response goals above, then click "Find Optimal Solutions" to maximize combined Derringer-Suich Desirability (D).'}
          </p>
          <button type="button" class="glass-btn-primary mt-2" id="numopt-empty-solve">
            ▶ ${escapeHtml(t('opt.solve'))}
          </button>
        </div>
      `;
      resultsRegion.querySelector('#numopt-empty-solve')?.addEventListener('click', () => runOptimization());
      return;
    }

    const sols = Array.isArray(st.result.solutions) ? st.result.solutions : [];
    if (sols.length === 0) {
      resultsRegion.innerHTML = `
        <div class="alert-warning">
          <span class="alert-icon">⚠</span>
          <div class="alert-content">
            <div class="alert-title">${escapeHtml(t('opt.solutions'))}</div>
            <div class="alert-body">${escapeHtml(t('opt.noSolutions'))}</div>
          </div>
        </div>
      `;
      return;
    }

    if (st.selectedSolIdx >= sols.length) st.selectedSolIdx = 0;
    const selectedSol = sols[st.selectedSolIdx];
    const bestD = sols[0]?.overall_desirability ?? 0;

    resultsRegion.innerHTML = `
      <!-- Optimization Summary KPIs -->
      <div class="kpi-grid">
        <div class="glass-card kpi-card ${bestD >= 0.75 ? 'kpi-good' : bestD >= 0.45 ? 'kpi-warn' : 'kpi-bad'}">
          <div class="kpi-label">${escapeHtml(t('opt.desirability'))} (#1)</div>
          <div class="kpi-value">${formatNum(bestD, 4)}</div>
          <div class="kpi-sub">${formatPct(bestD, 1, true)} of ideal target</div>
        </div>
        <div class="glass-card kpi-card kpi-primary">
          <div class="kpi-label">${escapeHtml(t('opt.solutions'))}</div>
          <div class="kpi-value">${sols.length}</div>
          <div class="kpi-sub">${st.result.num_evaluations ?? 0} Nelder-Mead evals</div>
        </div>
        <div class="glass-card kpi-card">
          <div class="kpi-label">${escapeHtml(t('opt.selected'))}</div>
          <div class="kpi-value">#${selectedSol.rank}</div>
          <div class="kpi-sub">D = ${formatNum(selectedSol.overall_desirability, 4)}</div>
        </div>
      </div>

      <!-- Result View Tabs + Quick Handoff Actions -->
      <div class="flex items-center justify-between flex-wrap gap-2">
        <div class="glass-tabs" role="tablist">
          <button type="button" class="glass-tab ${st.activeTab === 'solutions' ? 'active' : ''}" data-opt-tab="solutions">
            📋 ${escapeHtml(t('opt.solutions'))} (${sols.length})
          </button>
          <button type="button" class="glass-tab ${st.activeTab === 'ramps' ? 'active' : ''}" data-opt-tab="ramps">
            📈 ${escapeHtml(t('opt.ramps'))}
          </button>
          <button type="button" class="glass-tab ${st.activeTab === 'bars' ? 'active' : ''}" data-opt-tab="bars">
            📊 ${escapeHtml(t('opt.bars'))}
          </button>
          <button type="button" class="glass-tab ${st.activeTab === 'contour' ? 'active' : ''}" data-opt-tab="contour">
            🗺 ${escapeHtml(t('opt.contour'))}
          </button>
          <button type="button" class="glass-tab ${st.activeTab === 'surface3d' ? 'active' : ''}" data-opt-tab="surface3d">
            🧊 ${escapeHtml(t('opt.surface3d'))}
          </button>
        </div>
        <div class="flex items-center gap-2 flex-wrap">
          <button type="button" class="glass-btn glass-btn-sm" id="numopt-use-factors">
            🎛 ${state.lang === 'th' ? 'ส่งไป Factors Tool' : 'Use in Factors Tool'}
          </button>
          <button type="button" class="glass-btn glass-btn-sm" id="numopt-send-pred">
            🎯 ${escapeHtml(t('opt.sendToPrediction'))}
          </button>
          <button type="button" class="glass-btn glass-btn-success glass-btn-sm" id="numopt-send-confirm">
            ✓ ${state.lang === 'th' ? 'ส่งไป Confirmation' : 'Send to Confirmation'}
          </button>
        </div>
      </div>

      <div id="numopt-tab-body"></div>
    `;

    resultsRegion.querySelectorAll('[data-opt-tab]').forEach((btn) => {
      btn.addEventListener('click', () => {
        st.activeTab = btn.dataset.optTab;
        renderResults();
      });
    });

    resultsRegion.querySelector('#numopt-use-factors')?.addEventListener('click', () => {
      applySolutionToFactors(sols[st.selectedSolIdx], null);
    });
    resultsRegion.querySelector('#numopt-send-pred')?.addEventListener('click', () => {
      applySolutionToFactors(sols[st.selectedSolIdx], 'pointPrediction');
    });
    resultsRegion.querySelector('#numopt-send-confirm')?.addEventListener('click', () => {
      applySolutionToFactors(sols[st.selectedSolIdx], 'confirmation');
    });

    const tabHost = resultsRegion.querySelector('#numopt-tab-body');

    if (st.activeTab === 'solutions') {
      const fHeaders = design.factors
        .map((f) => `<th class="${isNumericFactor(f) ? 'num' : ''}">${escapeHtml(f.id)}: ${escapeHtml(f.name)}${f.units ? ` <span class="text-xs text-muted">(${escapeHtml(f.units)})</span>` : ''}</th>`)
        .join('');
      const respNames = st.result.response_names || [];
      const rHeaders = respNames
        .map((rn, i) => {
          const rIdx = st.lastConfigRespIndices[i] ?? i;
          const rDef = design.responses[rIdx];
          const units = rDef?.units ? ` <span class="text-xs text-muted">(${escapeHtml(rDef.units)})</span>` : '';
          return `<th class="num">${escapeHtml(rDef?.id || `R${rIdx + 1}`)}: ${escapeHtml(rn)}${units}</th>`;
        })
        .join('');

      const rowsMarkup = sols
        .map((sol, idx) => {
          const isSel = idx === st.selectedSolIdx;
          const fCells = (sol.factor_values || [])
            .map((v, fi) => {
              const isNum = isNumericFactor(design.factors[fi]);
              return `<td class="${isNum ? 'num' : ''}">${isNum ? formatNum(v, 3) : escapeHtml(v)}</td>`;
            })
            .join('');
          const rCells = (sol.predicted_responses || [])
            .map((v) => `<td class="num">${formatNum(v, 3)}</td>`)
            .join('');
          const dVal = Number(sol.overall_desirability) || 0;
          const dPct = Math.max(0, Math.min(100, dVal * 100));
          const barCol = dVal >= 0.75 ? 'var(--accent-emerald)' : dVal >= 0.45 ? 'var(--accent-amber)' : 'var(--accent-crimson)';

          return `
            <tr data-sol-idx="${idx}" class="${isSel ? 'row-selected' : ''}" style="cursor:pointer;">
              <td class="text-center">
                <input type="radio" name="numopt-selected-sol" value="${idx}" ${isSel ? 'checked' : ''} aria-label="Select solution ${sol.rank}" />
              </td>
              <td class="num"><strong>${sol.rank}</strong></td>
              ${fCells}
              ${rCells}
              <td class="num">
                <div class="flex items-center justify-end gap-2">
                  <div style="width:52px;height:6px;border-radius:999px;background:var(--sci-border);overflow:hidden;">
                    <div style="width:${dPct.toFixed(1)}%;height:100%;background:${barCol};"></div>
                  </div>
                  <span class="glass-badge ${desirabilityBadgeClass(dVal)}">${formatNum(dVal, 4)}</span>
                </div>
              </td>
              <td>
                <div class="flex items-center gap-1">
                  <button type="button" class="glass-btn glass-btn-sm" data-row-action="factors" data-sol-idx="${idx}" title="Apply to Factors Tool">🎛</button>
                  <button type="button" class="glass-btn glass-btn-sm" data-row-action="confirm" data-sol-idx="${idx}" title="Send to Confirmation">✓</button>
                </div>
              </td>
            </tr>
          `;
        })
        .join('');

      tabHost.innerHTML = `
        <section class="scientific-surface">
          <div class="table-toolbar">
            <span class="scientific-surface-title">${escapeHtml(t('opt.solutions'))}</span>
            <button type="button" class="glass-btn glass-btn-sm" id="numopt-copy-sols">
              📋 ${escapeHtml(t('anova.copyTable'))}
            </button>
          </div>
          <div class="stat-table-wrap">
            <table class="stat-table" id="numopt-solutions-table">
              <thead>
                <tr>
                  <th style="width:42px;"></th>
                  <th class="num">${escapeHtml(t('opt.solutionNum'))}</th>
                  ${fHeaders}
                  ${rHeaders}
                  <th class="num">${escapeHtml(t('opt.desirability'))}</th>
                  <th style="width:86px;"></th>
                </tr>
              </thead>
              <tbody>${rowsMarkup}</tbody>
            </table>
          </div>
        </section>
      `;

      tabHost.querySelector('#numopt-copy-sols')?.addEventListener('click', async () => {
        try {
          await copyTableHtml(tabHost.querySelector('#numopt-solutions-table'));
          ctx.toast(t('anova.copied'), 'good');
        } catch (err) {
          ctx.toast(err.message || 'Copy failed', 'error');
        }
      });

      tabHost.querySelectorAll('tbody tr[data-sol-idx]').forEach((tr) => {
        tr.addEventListener('click', (ev) => {
          const actionBtn = ev.target.closest('[data-row-action]');
          const idx = Number(tr.dataset.solIdx);
          if (actionBtn) {
            ev.stopPropagation();
            st.selectedSolIdx = idx;
            const act = actionBtn.dataset.rowAction;
            applySolutionToFactors(sols[idx], act === 'confirm' ? 'confirmation' : null);
            return;
          }
          st.selectedSolIdx = idx;
          renderResults();
        });
      });
    } else if (st.activeTab === 'ramps') {
      const solOptions = sols
        .map(
          (s, i) =>
            `<option value="${i}" ${i === st.selectedSolIdx ? 'selected' : ''}>Solution #${s.rank} — D = ${formatNum(s.overall_desirability, 4)}</option>`
        )
        .join('');

      tabHost.innerHTML = `
        <div class="chart-frame">
          <div class="chart-header">
            <div class="chart-title-group">
              <h3 class="chart-title">${escapeHtml(t('opt.ramps'))}</h3>
              <span class="chart-subtitle">Derringer-Suich individual desirability ramps with optimal setting markers</span>
            </div>
            <div class="chart-toolbar">
              <select class="glass-select sm" id="numopt-ramp-sol" style="width:auto;">${solOptions}</select>
            </div>
          </div>
          <div class="chart-svg-host" id="numopt-ramps-host"></div>
        </div>
      `;

      const host = tabHost.querySelector('#numopt-ramps-host');
      const drawRamps = () => {
        const sol = sols[st.selectedSolIdx] || sols[0];
        const svg = renderDesirabilityRamps(
          host,
          {
            solution: sol,
            factorGoals: st.factorGoals.map(formatGoalForRamps),
            responseGoals: st.responseGoals.map(formatGoalForRamps),
            factors: design.factors,
            responses: design.responses,
          },
          { theme: ctx.state.theme }
        );
        attachChartToolbar(host, svg, `luminadoe_desirability_ramps_sol${sol.rank}`);
      };
      drawRamps();
      tabHost.querySelector('#numopt-ramp-sol')?.addEventListener('change', (e) => {
        st.selectedSolIdx = Number(e.target.value) || 0;
        drawRamps();
      });
    } else if (st.activeTab === 'bars') {
      const solOptions = sols
        .map(
          (s, i) =>
            `<option value="${i}" ${i === st.selectedSolIdx ? 'selected' : ''}>Solution #${s.rank} — D = ${formatNum(s.overall_desirability, 4)}</option>`
        )
        .join('');

      tabHost.innerHTML = `
        <div class="chart-frame">
          <div class="chart-header">
            <div class="chart-title-group">
              <h3 class="chart-title">${escapeHtml(t('opt.bars'))}</h3>
              <span class="chart-subtitle">Individual desirabilities (dᵢ) and geometric-mean combined desirability (D)</span>
            </div>
            <div class="chart-toolbar">
              <select class="glass-select sm" id="numopt-bars-sol" style="width:auto;">${solOptions}</select>
            </div>
          </div>
          <div class="chart-svg-host" id="numopt-bars-host"></div>
        </div>
      `;

      const host = tabHost.querySelector('#numopt-bars-host');
      const drawBars = () => {
        const sol = sols[st.selectedSolIdx] || sols[0];
        const svg = renderDesirabilityBars(host, sol, { theme: ctx.state.theme });
        attachChartToolbar(host, svg, `luminadoe_desirability_bars_sol${sol.rank}`);
      };
      drawBars();
      tabHost.querySelector('#numopt-bars-sol')?.addEventListener('change', (e) => {
        st.selectedSolIdx = Number(e.target.value) || 0;
        drawBars();
      });
    } else if (st.activeTab === 'contour') {
      renderGridTabShell(tabHost, 'contour');
    } else if (st.activeTab === 'surface3d') {
      renderGridTabShell(tabHost, 'surface3d');
    }
  }

  // Subscribe to Factors Tool changes for live 2D/3D Desirability re-slicing (coalesced + AbortSignal)
  const unsubscribeHeld = ctx.onHeldValuesChange(() => {
    if (destroyed) return;
    if (st.activeTab !== 'contour' && st.activeTab !== 'surface3d') return;
    const tabHost = resultsRegion.querySelector('#numopt-tab-body');
    if (!tabHost) return;
    if (heldDebounceTimer) clearTimeout(heldDebounceTimer);
    heldDebounceTimer = setTimeout(() => {
      heldDebounceTimer = null;
      if (!destroyed && (st.activeTab === 'contour' || st.activeTab === 'surface3d')) {
        loadAndRenderDesirabilityGrid(tabHost, st.activeTab, st.activeTab === 'surface3d');
      }
    }, 45);
  });

  renderCriteriaRows();
  renderResults();

  return () => {
    destroyed = true;
    if (heldDebounceTimer) {
      clearTimeout(heldDebounceTimer);
      heldDebounceTimer = null;
    }
    desirabilityGridRunner.cancel();
    destroy3D();
    if (typeof unsubscribeHeld === 'function') unsubscribeHeld();
    if (typeof ctx.setAxisRoles === 'function') ctx.setAxisRoles({});
  };
}

/* ==========================================================================
   2. Graphical Optimization View (Overlay / Sweet Spot Plot)
   ========================================================================== */

export function renderGraphicalOpt(container, ctx) {
  const { state } = ctx;
  const design = state.design;
  const numFactorIndices = getNumericFactorIndices(design);

  if (!design || !design.responses?.length || numFactorIndices.length < 2) {
    container.innerHTML = `
      <div class="stage-content">
        <div class="glass-card empty-state">
          <h3 class="empty-state-title">${escapeHtml(t('opt.graphicalTitle'))}</h3>
          <p>${
            !design
              ? escapeHtml(t('app.noDesign'))
              : 'Graphical Overlay (Sweet Spot) plots require at least 2 numeric factors and 1 response with data.'
          }</p>
        </div>
      </div>
    `;
    return () => {};
  }

  const st = getGraphicalViewState(design);
  let destroyed = false;
  let heldDebounceTimer = null;
  let reqSeq = 0;

  const syncAxisRoles = () => {
    if (typeof ctx.setAxisRoles === 'function') {
      ctx.setAxisRoles({ [st.factorX]: 'X', [st.factorY]: 'Y' });
    }
  };

  const factorOptionsHtml = (selectedIdx) =>
    numFactorIndices
      .map((fi) => {
        const f = design.factors[fi];
        return `<option value="${fi}" ${fi === selectedIdx ? 'selected' : ''}>${escapeHtml(f.id)}: ${escapeHtml(f.name)}</option>`;
      })
      .join('');

  const hasOptSol = Array.isArray(state.lastOptSolutions) && state.lastOptSolutions.length > 0;

  container.innerHTML = `
    <div class="stage-content" data-view="graphical-opt">
      <div class="view-header">
        <div>
          <h1 class="view-title">${escapeHtml(t('opt.graphicalTitle'))}</h1>
          <p class="view-subtitle">${escapeHtml(t('opt.graphicalSubtitle'))}</p>
        </div>
        <div class="view-actions">
          <button type="button" class="glass-btn" id="gopt-autoseed-btn">
            ✨ ${state.lang === 'th' ? 'ตั้งค่าเกณฑ์อัตโนมัติ' : 'Auto-Seed Sweet Spot'}
          </button>
          <button type="button" class="glass-btn" id="gopt-from-num-btn" title="Copy bounds from Numerical Optimization criteria">
            ⇄ ${state.lang === 'th' ? 'ดึงจาก Numerical' : 'Sync from Numerical'}
          </button>
          <button type="button" class="glass-btn-primary" id="gopt-render-btn">
            🗺 ${state.lang === 'th' ? 'สร้างกราฟ Overlay' : 'Render Overlay Plot'}
          </button>
        </div>
      </div>

      <div class="split-pane">
        <!-- Left: Criteria & Axis Controls -->
        <div class="flex-col gap-3">
          <section class="scientific-surface">
            <div class="scientific-surface-header">
              <h2 class="scientific-surface-title">${escapeHtml(t('opt.overlayCriteria'))}</h2>
            </div>
            <div class="stat-table-wrap">
              <table class="stat-table" id="gopt-criteria-table">
                <thead>
                  <tr>
                    <th style="width:34px;">On</th>
                    <th>${escapeHtml(t('common.response'))}</th>
                    <th style="width:94px;">${escapeHtml(t('opt.lowerLimit'))}</th>
                    <th style="width:94px;">${escapeHtml(t('opt.upperLimit'))}</th>
                  </tr>
                </thead>
                <tbody id="gopt-criteria-body"></tbody>
              </table>
            </div>
          </section>

          <section class="glass-card p-3 flex-col gap-3">
            <div class="form-grid" style="grid-template-columns:1fr 1fr;">
              <div class="form-field">
                <label class="form-label" for="gopt-axis-x">${escapeHtml(t('graphs.xAxis'))}</label>
                <select id="gopt-axis-x" class="glass-select sm">${factorOptionsHtml(st.factorX)}</select>
              </div>
              <div class="form-field">
                <label class="form-label" for="gopt-axis-y">${escapeHtml(t('graphs.yAxis'))}</label>
                <select id="gopt-axis-y" class="glass-select sm">${factorOptionsHtml(st.factorY)}</select>
              </div>
            </div>
            <div class="flex items-center justify-between flex-wrap gap-2">
              <label class="flex items-center gap-2 text-xs">
                <span class="text-muted">Grid</span>
                <select id="gopt-res" class="glass-select sm" style="width:auto;">
                  <option value="31" ${st.resolution === 31 ? 'selected' : ''}>31 × 31</option>
                  <option value="41" ${st.resolution === 41 ? 'selected' : ''}>41 × 41</option>
                  <option value="61" ${st.resolution === 61 ? 'selected' : ''}>61 × 61</option>
                </select>
              </label>
              <label class="flex items-center gap-1 text-xs" style="cursor:pointer;${hasOptSol ? '' : 'opacity:0.55;'}">
                <input type="checkbox" id="gopt-opt-star" ${st.showOptimalStar && hasOptSol ? 'checked' : ''} ${hasOptSol ? '' : 'disabled'} />
                <span>★ ${state.lang === 'th' ? 'แสดงจุดเหมาะสม #1' : 'Optimal Solution #1 Star'}</span>
              </label>
            </div>
            <div id="gopt-clicked-card" style="display:none;" class="alert-info"></div>
          </section>
        </div>

        <!-- Right: Sweet Spot KPI + Overlay Plot -->
        <div class="flex-col gap-3">
          <div class="flex items-center justify-between flex-wrap gap-2">
            <div class="flex items-center gap-2 flex-wrap">
              <span class="glass-pill" id="gopt-feasible-pill" style="font-weight:700;">
                ${escapeHtml(t('opt.sweetSpotArea'))}: —
              </span>
              <span class="glass-badge badge-neutral" id="gopt-constraints-badge">0 constraints</span>
            </div>
            <span class="text-xs text-muted" id="gopt-slice-info"></span>
          </div>

          <div class="chart-frame">
            <div class="chart-header">
              <div class="chart-title-group">
                <h3 class="chart-title">${escapeHtml(t('opt.graphicalTitle'))}</h3>
                <span class="chart-subtitle">${escapeHtml(t('graphs.clickFlagHint'))}</span>
              </div>
            </div>
            <div class="chart-svg-host" id="gopt-chart-host"></div>
          </div>
        </div>
      </div>
    </div>
  `;

  const criteriaBody = container.querySelector('#gopt-criteria-body');
  const chartHost = container.querySelector('#gopt-chart-host');
  const feasiblePill = container.querySelector('#gopt-feasible-pill');
  const constraintsBadge = container.querySelector('#gopt-constraints-badge');
  const sliceInfo = container.querySelector('#gopt-slice-info');
  const clickedCard = container.querySelector('#gopt-clicked-card');
  const axisXSel = container.querySelector('#gopt-axis-x');
  const axisYSel = container.querySelector('#gopt-axis-y');
  const resSel = container.querySelector('#gopt-res');
  const starChk = container.querySelector('#gopt-opt-star');
  const renderBtn = container.querySelector('#gopt-render-btn');

  function renderCriteriaTable() {
    criteriaBody.innerHTML = design.responses
      .map((r, idx) => {
        const c = st.criteria[idx];
        const stats = getObservedResponseStats(design, idx);
        const disabled = !stats.hasData;
        return `
          <tr data-idx="${idx}" style="${disabled || !c.enabled ? 'opacity:0.58;' : ''}">
            <td class="text-center">
              <input type="checkbox" data-field="enabled" ${c.enabled && !disabled ? 'checked' : ''} ${disabled ? 'disabled' : ''} />
            </td>
            <td>
              <div><strong>${escapeHtml(r.id)}: ${escapeHtml(r.name)}</strong>${r.units ? ` <span class="text-xs text-muted">(${escapeHtml(r.units)})</span>` : ''}</div>
              <div class="form-hint">${stats.hasData ? `[${formatNum(stats.min, 2)}, ${formatNum(stats.max, 2)}]` : 'No data'}</div>
            </td>
            <td>
              <input type="number" step="any" class="glass-input sm num" data-field="lower"
                value="${c.lower !== null && c.lower !== undefined && Number.isFinite(Number(c.lower)) ? c.lower : ''}"
                placeholder="— min" ${disabled || !c.enabled ? 'disabled' : ''} />
            </td>
            <td>
              <input type="number" step="any" class="glass-input sm num" data-field="upper"
                value="${c.upper !== null && c.upper !== undefined && Number.isFinite(Number(c.upper)) ? c.upper : ''}"
                placeholder="max —" ${disabled || !c.enabled ? 'disabled' : ''} />
            </td>
          </tr>
        `;
      })
      .join('');
  }

  criteriaBody.addEventListener('change', (ev) => {
    const tr = ev.target.closest('tr[data-idx]');
    if (!tr) return;
    const idx = Number(tr.dataset.idx);
    const field = ev.target.dataset.field;
    const c = st.criteria[idx];
    if (!c) return;

    if (field === 'enabled') {
      c.enabled = ev.target.checked;
      renderCriteriaTable();
    } else if (field === 'lower' || field === 'upper') {
      const raw = ev.target.value.trim();
      if (raw === '') {
        c[field] = null;
      } else {
        const v = Number(raw);
        c[field] = Number.isFinite(v) ? v : null;
      }
    }
  });

  function updateSliceSummary() {
    const heldParts = [];
    design.factors.forEach((f, idx) => {
      if (idx === st.factorX || idx === st.factorY) return;
      const val = ctx.state.heldValues?.[idx];
      const txt = isNumericFactor(f) ? formatNum(val, 2) : String(val ?? '');
      heldParts.push(`${f.id}=${txt}`);
    });
    sliceInfo.textContent = heldParts.length ? `Held: ${heldParts.join(' · ')}` : '';
  }

  function showClickedPointBanner(x, y, values, isFeas) {
    const fx = design.factors[st.factorX];
    const fy = design.factors[st.factorY];
    st.lastClickedPoint = { x, y, values, isFeas };
    clickedCard.style.display = 'flex';
    clickedCard.className = isFeas ? 'alert-good' : 'alert-warning';
    const valLines = (values || [])
      .map((v) => `${escapeHtml(v.name)}: <strong>${formatNum(v.value, 3)}</strong>${v.units ? ' ' + escapeHtml(v.units) : ''}`)
      .join(' · ');

    clickedCard.innerHTML = `
      <span class="alert-icon">${isFeas ? '✓' : '⚠'}</span>
      <div class="alert-content">
        <div class="alert-title">
          ${escapeHtml(fx.id)}=${formatNum(x, 3)}, ${escapeHtml(fy.id)}=${formatNum(y, 3)} —
          ${isFeas ? escapeHtml(t('opt.feasible')) : escapeHtml(t('opt.infeasible'))}
        </div>
        <div class="alert-body text-xs">${valLines}</div>
        <div class="flex gap-2 mt-2">
          <button type="button" class="glass-btn glass-btn-sm" id="gopt-send-pt-factors">🎛 Use in Factors Tool</button>
          <button type="button" class="glass-btn glass-btn-sm" id="gopt-send-pt-pred">🎯 Point Prediction</button>
        </div>
      </div>
    `;

    const applyPt = (navTo) => {
      const nextHeld = [...(ctx.state.heldValues || [])];
      nextHeld[st.factorX] = x;
      nextHeld[st.factorY] = y;
      ctx.setHeldValues(nextHeld);
      if (navTo) ctx.navigate(navTo);
      else ctx.toast('Clicked overlay coordinates applied to Factors Tool.', 'good');
    };
    clickedCard.querySelector('#gopt-send-pt-factors')?.addEventListener('click', () => applyPt(null));
    clickedCard.querySelector('#gopt-send-pt-pred')?.addEventListener('click', () => applyPt('pointPrediction'));
  }

  const overlayRunner = createLatestRunner(async (_arg, signal) => {
    if (destroyed || signal?.aborted) return;
    const { configs, validIndices } = buildFittableConfigs(design, ctx);
    if (configs.length === 0) {
      chartHost.innerHTML = `<div class="empty-state">No responses with sufficient data to plot overlay.</div>`;
      return;
    }

    const activeCriteria = [];
    for (const c of st.criteria) {
      if (!c.enabled || !validIndices.has(c.response_index)) continue;
      const lo = c.lower !== null && c.lower !== undefined && Number.isFinite(Number(c.lower)) ? Number(c.lower) : null;
      const hi = c.upper !== null && c.upper !== undefined && Number.isFinite(Number(c.upper)) ? Number(c.upper) : null;
      if (lo === null && hi === null) continue;
      if (lo !== null && hi !== null && lo > hi) {
        const rDef = design.responses[c.response_index];
        ctx.toast(`Response ${rDef?.id || c.response_index + 1}: Lower limit (${lo}) must be ≤ Upper limit (${hi}).`, 'warn');
        return;
      }
      activeCriteria.push({ response_index: c.response_index, lower: lo, upper: hi });
    }

    const mySeq = ++reqSeq;
    syncAxisRoles();
    updateSliceSummary();
    constraintsBadge.textContent = `${activeCriteria.length} constraint${activeCriteria.length === 1 ? '' : 's'}`;

    if (!st.lastOverlay) {
      chartHost.innerHTML = `<div class="empty-state"><span class="loading-spinner"></span><span>${escapeHtml(t('common.loading'))}</span></div>`;
    }

    try {
      const t0 = performance.now();
      const overlay = await api.overlayGrid(
        {
          table: design,
          configs,
          criteria: activeCriteria,
          factor_x: st.factorX,
          factor_y: st.factorY,
          held_values: ctx.state.heldValues,
          res_x: st.resolution,
          res_y: st.resolution,
        },
        { signal }
      );
      if (typeof ctx.recordLatency === 'function') {
        ctx.recordLatency(performance.now() - t0);
      }
      if (destroyed || signal?.aborted || mySeq !== reqSeq) return;

      st.lastOverlay = overlay;
      st.lastSentCriteria = activeCriteria;

      const frac = Number(overlay.feasible_fraction) || 0;
      feasiblePill.innerHTML = `
        <span class="status-dot ${frac > 0 ? 'good' : 'error'}"></span>
        ${escapeHtml(t('opt.sweetSpotArea'))}: <strong>${formatPct(frac, 1, true)}</strong>
      `;
      feasiblePill.style.borderColor = frac > 0 ? 'var(--accent-emerald-border)' : 'var(--accent-crimson-border)';
      feasiblePill.style.color = frac > 0 ? 'var(--accent-emerald)' : 'var(--accent-crimson)';

      // Optional optimal solution #1 star marker
      let optimalPoint = null;
      const topSol = ctx.state.lastOptSolutions?.[0];
      if (st.showOptimalStar && topSol && Array.isArray(topSol.factor_values)) {
        const ox = Number(topSol.factor_values[st.factorX]);
        const oy = Number(topSol.factor_values[st.factorY]);
        if (Number.isFinite(ox) && Number.isFinite(oy)) {
          optimalPoint = {
            x: ox,
            y: oy,
            label: `Optimal Solution #${topSol.rank} (D = ${formatNum(topSol.overall_desirability, 3)})`,
          };
        }
      }

      const svg = renderOverlayPlot(chartHost, overlay, {
        criteria: activeCriteria,
        optimalPoint,
        theme: ctx.state.theme,
        onClickPoint: (x, y, values, isFeas) => {
          showClickedPointBanner(x, y, values, isFeas);
        },
      });
      attachChartToolbar(chartHost, svg, 'luminadoe_overlay_sweetspot');
    } catch (err) {
      if (isAbortError(err) || signal?.aborted) return;
      if (!destroyed && mySeq === reqSeq) {
        chartHost.innerHTML = `<div class="alert-critical"><span class="alert-icon">✖</span><div class="alert-body">${escapeHtml(err.message || 'Overlay computation failed')}</div></div>`;
        ctx.toast(err.message || 'Overlay computation failed', 'error');
      }
    }
  });

  function computeAndRenderOverlay() {
    if (destroyed) return;
    overlayRunner();
  }

  renderBtn.addEventListener('click', () => computeAndRenderOverlay());

  container.querySelector('#gopt-autoseed-btn')?.addEventListener('click', () => {
    st.criteria = buildDefaultOverlayCriteria(design);
    renderCriteriaTable();
    computeAndRenderOverlay();
  });

  container.querySelector('#gopt-from-num-btn')?.addEventListener('click', () => {
    const numSt = numericalStateMap.get(design);
    if (!numSt) {
      ctx.toast('No Numerical Optimization goals set yet — using auto-seeded bounds.', 'info');
      st.criteria = buildDefaultOverlayCriteria(design);
    } else {
      st.criteria = numSt.responseGoals.map((rg) => {
        if (rg.goal === 'None') {
          return { response_index: rg.response_index, enabled: false, lower: null, upper: null };
        }
        if (rg.goal === 'Maximize') {
          return {
            response_index: rg.response_index,
            enabled: true,
            lower: roundNice(rg.lower + 0.5 * (rg.upper - rg.lower)),
            upper: null,
          };
        }
        if (rg.goal === 'Minimize') {
          return {
            response_index: rg.response_index,
            enabled: true,
            lower: null,
            upper: roundNice(rg.lower + 0.5 * (rg.upper - rg.lower)),
          };
        }
        return {
          response_index: rg.response_index,
          enabled: true,
          lower: rg.lower,
          upper: rg.upper,
        };
      });
      ctx.toast('Synced specification windows from Numerical Optimization goals.', 'good');
    }
    renderCriteriaTable();
    computeAndRenderOverlay();
  });

  axisXSel.addEventListener('change', () => {
    const nextX = Number(axisXSel.value);
    if (nextX === st.factorY) {
      st.factorY = st.factorX;
      axisYSel.value = String(st.factorY);
    }
    st.factorX = nextX;
    computeAndRenderOverlay();
  });

  axisYSel.addEventListener('change', () => {
    const nextY = Number(axisYSel.value);
    if (nextY === st.factorX) {
      st.factorX = st.factorY;
      axisXSel.value = String(st.factorX);
    }
    st.factorY = nextY;
    computeAndRenderOverlay();
  });

  resSel.addEventListener('change', () => {
    st.resolution = Number(resSel.value) || 41;
    computeAndRenderOverlay();
  });

  starChk?.addEventListener('change', () => {
    st.showOptimalStar = starChk.checked;
    computeAndRenderOverlay();
  });

  const unsubscribeHeld = ctx.onHeldValuesChange(() => {
    if (destroyed) return;
    if (heldDebounceTimer) clearTimeout(heldDebounceTimer);
    heldDebounceTimer = setTimeout(() => {
      heldDebounceTimer = null;
      if (!destroyed) computeAndRenderOverlay();
    }, 45);
  });

  renderCriteriaTable();
  computeAndRenderOverlay();

  return () => {
    destroyed = true;
    if (heldDebounceTimer) {
      clearTimeout(heldDebounceTimer);
      heldDebounceTimer = null;
    }
    overlayRunner.cancel();
    if (typeof unsubscribeHeld === 'function') unsubscribeHeld();
    if (typeof ctx.setAxisRoles === 'function') ctx.setAxisRoles({});
  };
}

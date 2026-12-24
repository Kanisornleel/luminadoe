/**
 * LuminaDOE — Post-Analysis Views
 * Exports:
 *   - renderPointPrediction(container, ctx) : Design-Expert Point Prediction (CI / PI / TI)
 *   - renderConfirmation(container, ctx)    : Confirmation Run Validation (PASS / FAIL Verdicts)
 *
 * Pure ES2022, zero external dependencies.
 */

import api, { copyTableHtml } from '../api.js';
import { t, formatNum } from '../i18n.js';

const pointPredStateMap = new WeakMap();
const confirmStateMap = new WeakMap();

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

function defaultCenterValues(design) {
  return (design?.factors || []).map((f) => {
    if (isNumericFactor(f)) {
      const { low, high } = getFactorBounds(f);
      return 0.5 * (low + high);
    }
    return getFactorLevels(f)[0] ?? '';
  });
}

function codedOf(f, actual) {
  const { low, high } = getFactorBounds(f);
  const mid = 0.5 * (low + high);
  const half = 0.5 * (high - low);
  if (!Number.isFinite(Number(actual)) || Math.abs(half) < 1e-12) return 0;
  return (Number(actual) - mid) / half;
}

function formatCoded(c) {
  if (!Number.isFinite(c)) return '0.00';
  const clean = Math.abs(c) < 1e-9 ? 0 : c;
  return `${clean >= 0 ? '+' : ''}${clean.toFixed(2)}`;
}

function formatTransformLabel(spec) {
  if (!spec || spec.type === 'None') return '';
  if (spec.type === 'Power') return `Power (λ=${formatNum(spec.lambda, 2)})`;
  return String(spec.type || '');
}

function parseObservedInput(text) {
  const tokens = String(text ?? '')
    .split(/[\s,;]+/)
    .map((s) => s.trim())
    .filter(Boolean);
  const nums = [];
  for (const tok of tokens) {
    const v = Number(tok);
    if (Number.isFinite(v)) nums.push(v);
  }
  return nums;
}

function getPointPredState(design) {
  let st = pointPredStateMap.get(design);
  if (!st) {
    st = {
      nConfirm: 1,
      alpha: 0.05,
      tiProportion: 0.99,
      results: [],
    };
    pointPredStateMap.set(design, st);
  }
  return st;
}

function getConfirmState(design) {
  let st = confirmStateMap.get(design);
  if (!st) {
    st = {
      alpha: 0.05,
      inputsByResp: (design?.responses || []).map(() => ''),
      refPredictions: [],
      results: [],
    };
    confirmStateMap.set(design, st);
  } else if (st.inputsByResp.length !== (design?.responses?.length || 0)) {
    st.inputsByResp = (design?.responses || []).map((_, i) => st.inputsByResp[i] ?? '');
    st.results = [];
  }
  return st;
}

function renderFactorStripHtml(design, heldValues, prefix) {
  return (design.factors || [])
    .map((f, idx) => {
      const val = heldValues?.[idx];
      const units = f.units ? `<span class="text-xs text-muted">(${escapeHtml(f.units)})</span>` : '';
      if (isNumericFactor(f)) {
        const { low, high } = getFactorBounds(f);
        const numVal = Number.isFinite(Number(val)) ? Number(val) : 0.5 * (low + high);
        const coded = codedOf(f, numVal);
        return `
          <div class="factor-control-card" data-factor-idx="${idx}">
            <div class="factor-control-top">
              <span class="factor-control-name">
                <span class="factor-control-code">${escapeHtml(f.id)}</span>
                ${escapeHtml(f.name)} ${units}
              </span>
              <span class="glass-badge badge-primary mono" data-coded-badge="${idx}">x = ${formatCoded(coded)}</span>
            </div>
            <input
              type="number"
              step="any"
              class="glass-input sm num"
              id="${prefix}-factor-${idx}"
              data-factor-input="${idx}"
              value="${Number(numVal.toFixed(4))}"
            />
            <div class="factor-bounds">
              <span>-1: ${formatNum(low, 2)}</span>
              <span>+1: ${formatNum(high, 2)}</span>
            </div>
          </div>
        `;
      }
      const levels = getFactorLevels(f);
      const cur = val !== undefined && val !== null ? String(val) : levels[0] ?? '';
      const opts = levels
        .map((lv) => `<option value="${escapeHtml(lv)}" ${String(lv) === cur ? 'selected' : ''}>${escapeHtml(lv)}</option>`)
        .join('');
      return `
        <div class="factor-control-card" data-factor-idx="${idx}">
          <div class="factor-control-top">
            <span class="factor-control-name">
              <span class="factor-control-code" style="background:var(--accent-violet-soft);color:var(--accent-violet);">${escapeHtml(f.id)}</span>
              ${escapeHtml(f.name)} ${units}
            </span>
            <span class="glass-badge badge-violet">${escapeHtml(t('wizard.categoric'))}</span>
          </div>
          <select class="glass-select sm" id="${prefix}-factor-${idx}" data-factor-input="${idx}">
            ${opts}
          </select>
        </div>
      `;
    })
    .join('');
}

function syncFactorStripDom(stripEl, design, heldValues) {
  if (!stripEl) return;
  (design.factors || []).forEach((f, idx) => {
    const input = stripEl.querySelector(`[data-factor-input="${idx}"]`);
    if (!input || document.activeElement === input) return;
    const val = heldValues?.[idx];
    if (isNumericFactor(f)) {
      const { low, high } = getFactorBounds(f);
      const numVal = Number.isFinite(Number(val)) ? Number(val) : 0.5 * (low + high);
      input.value = String(Number(numVal.toFixed(4)));
      const badge = stripEl.querySelector(`[data-coded-badge="${idx}"]`);
      if (badge) badge.textContent = `x = ${formatCoded(codedOf(f, numVal))}`;
    } else if (val !== undefined && val !== null) {
      input.value = String(val);
    }
  });
}

/* ==========================================================================
   1. Point Prediction View
   ========================================================================== */

export function renderPointPrediction(container, ctx) {
  const { state } = ctx;
  const design = state.design;

  if (!design || !design.factors?.length || !design.responses?.length) {
    container.innerHTML = `
      <div class="stage-content">
        <div class="glass-card empty-state">
          <h3 class="empty-state-title">${escapeHtml(t('post.pointPredTitle'))}</h3>
          <p>${escapeHtml(t('app.noDesign'))}</p>
          <button type="button" class="glass-btn-primary" data-action="go-wizard">${escapeHtml(t('ribbon.newDesign'))}</button>
        </div>
      </div>
    `;
    container.querySelector('[data-action="go-wizard"]')?.addEventListener('click', () => ctx.navigate('wizard'));
    return () => {};
  }

  const st = getPointPredState(design);
  const hasOpt = Array.isArray(state.lastOptSolutions) && state.lastOptSolutions.length > 0;
  let destroyed = false;
  let reqSeq = 0;
  let debounceTimer = null;

  container.innerHTML = `
    <div class="stage-content" data-view="point-prediction">
      <div class="view-header">
        <div>
          <h1 class="view-title">${escapeHtml(t('post.pointPredTitle'))}</h1>
          <p class="view-subtitle">${escapeHtml(t('post.pointPredSubtitle'))}</p>
        </div>
        <div class="view-actions">
          <button
            type="button"
            class="glass-btn ${hasOpt ? 'glass-btn-success' : ''}"
            id="pp-load-opt-btn"
            ${hasOpt ? '' : 'disabled title="Run Numerical Optimization first to unlock Solution #1"'}
          >
            ★ ${state.lang === 'th' ? 'โหลดสภาวะเหมาะสม #1' : 'Load Optimal Solution #1'}
          </button>
          <button type="button" class="glass-btn" id="pp-reset-center-btn">
            ⌖ ${escapeHtml(t('dock.resetCenter'))}
          </button>
          <button type="button" class="glass-btn-primary" id="pp-go-confirm-btn">
            ✓ ${escapeHtml(t('nav.confirmation'))}
          </button>
        </div>
      </div>

      <!-- Factor Settings & Interval Parameters -->
      <section class="glass-card p-4 flex-col gap-3">
        <div class="flex items-center justify-between flex-wrap gap-2">
          <span class="scientific-surface-title">
            🎛 ${escapeHtml(t('post.factorSettings'))}
            <span class="glass-badge badge-info">${state.lang === 'th' ? 'ซิงก์กับ Factors Tool' : 'Synced with Factors Tool'}</span>
          </span>
          <div class="flex items-center gap-3 flex-wrap">
            <label class="flex items-center gap-2 text-xs">
              <span class="form-label">${escapeHtml(t('post.nConfirm'))}</span>
              <input type="number" id="pp-n-confirm" class="glass-input sm num" style="width:68px;" min="1" max="500" step="1" value="${st.nConfirm}" />
            </label>
            <label class="flex items-center gap-2 text-xs">
              <span class="form-label">α</span>
              <input type="number" id="pp-alpha" class="glass-input sm num" style="width:76px;" min="0.001" max="0.5" step="0.01" value="${st.alpha}" />
            </label>
            <label class="flex items-center gap-2 text-xs">
              <span class="form-label">${escapeHtml(t('post.tiProp'))}</span>
              <select id="pp-ti-prop" class="glass-select sm" style="width:auto;">
                <option value="0.90" ${Math.abs(st.tiProportion - 0.90) < 1e-4 ? 'selected' : ''}>90% (0.90)</option>
                <option value="0.95" ${Math.abs(st.tiProportion - 0.95) < 1e-4 ? 'selected' : ''}>95% (0.95)</option>
                <option value="0.99" ${Math.abs(st.tiProportion - 0.99) < 1e-4 ? 'selected' : ''}>99% (0.99)</option>
              </select>
            </label>
            <button type="button" class="glass-btn glass-btn-sm" id="pp-recompute-btn">
              ↻ ${escapeHtml(t('post.predict'))}
            </button>
          </div>
        </div>
        <div class="form-grid" id="pp-factor-strip" style="grid-template-columns:repeat(auto-fill, minmax(200px, 1fr));">
          ${renderFactorStripHtml(design, ctx.state.heldValues, 'pp')}
        </div>
      </section>

      <!-- Point Prediction Results Table -->
      <div id="pp-results-host"></div>
    </div>
  `;

  const factorStrip = container.querySelector('#pp-factor-strip');
  const resultsHost = container.querySelector('#pp-results-host');
  const nConfirmInput = container.querySelector('#pp-n-confirm');
  const alphaInput = container.querySelector('#pp-alpha');
  const tiPropSelect = container.querySelector('#pp-ti-prop');

  factorStrip.addEventListener('input', (ev) => {
    const inp = ev.target.closest('[data-factor-input]');
    if (!inp) return;
    const idx = Number(inp.dataset.factorInput);
    const f = design.factors[idx];
    const nextHeld = [...(ctx.state.heldValues || defaultCenterValues(design))];
    if (isNumericFactor(f)) {
      const v = Number(inp.value);
      if (!Number.isFinite(v)) return;
      nextHeld[idx] = v;
      const badge = factorStrip.querySelector(`[data-coded-badge="${idx}"]`);
      if (badge) badge.textContent = `x = ${formatCoded(codedOf(f, v))}`;
    } else {
      nextHeld[idx] = inp.value;
    }
    ctx.setHeldValues(nextHeld);
  });

  container.querySelector('#pp-load-opt-btn')?.addEventListener('click', () => {
    const top = ctx.state.lastOptSolutions?.[0];
    if (!top || !Array.isArray(top.factor_values)) return;
    ctx.setHeldValues(top.factor_values);
    syncFactorStripDom(factorStrip, design, ctx.state.heldValues);
    ctx.toast(`Loaded Optimal Solution #${top.rank} (D = ${formatNum(top.overall_desirability, 3)}).`, 'good');
  });

  container.querySelector('#pp-reset-center-btn')?.addEventListener('click', () => {
    ctx.setHeldValues(defaultCenterValues(design));
    syncFactorStripDom(factorStrip, design, ctx.state.heldValues);
    ctx.toast('Factor settings reset to design center (0).', 'info');
  });

  container.querySelector('#pp-go-confirm-btn')?.addEventListener('click', () => {
    ctx.navigate('confirmation');
  });

  const scheduleCompute = (delay = 65) => {
    if (debounceTimer) clearTimeout(debounceTimer);
    debounceTimer = setTimeout(() => {
      if (!destroyed) computePredictions();
    }, delay);
  };

  nConfirmInput.addEventListener('change', () => {
    st.nConfirm = Math.max(1, Math.min(500, Math.round(Number(nConfirmInput.value) || 1)));
    nConfirmInput.value = String(st.nConfirm);
    computePredictions();
  });

  alphaInput.addEventListener('change', () => {
    const a = Number(alphaInput.value);
    st.alpha = Number.isFinite(a) && a > 0 && a < 1 ? a : 0.05;
    alphaInput.value = String(st.alpha);
    computePredictions();
  });

  tiPropSelect.addEventListener('change', () => {
    st.tiProportion = Number(tiPropSelect.value) || 0.99;
    computePredictions();
  });

  container.querySelector('#pp-recompute-btn')?.addEventListener('click', () => computePredictions());

  async function computePredictions() {
    const mySeq = ++reqSeq;
    const factorValues = ctx.state.heldValues?.length === design.factors.length
      ? ctx.state.heldValues
      : defaultCenterValues(design);

    if (st.results.length === 0) {
      resultsHost.innerHTML = `<div class="glass-card empty-state"><span class="loading-spinner"></span><span>${escapeHtml(t('common.loading'))}</span></div>`;
    }

    const t0 = performance.now();
    const settled = await Promise.allSettled(
      design.responses.map((r, rIdx) => {
        const cfg = ctx.getAnalysisConfig(rIdx);
        return api.pointPrediction({
          table: design,
          config: cfg,
          factor_values: factorValues,
          n_confirm: st.nConfirm,
          alpha: st.alpha,
          ti_proportion: st.tiProportion,
        });
      })
    );
    if (typeof ctx.recordLatency === 'function') {
      ctx.recordLatency(performance.now() - t0);
    }
    if (destroyed || mySeq !== reqSeq) return;

    st.results = settled.map((entry, rIdx) => ({
      respIdx: rIdx,
      response: design.responses[rIdx],
      config: ctx.getAnalysisConfig(rIdx),
      ok: entry.status === 'fulfilled',
      data: entry.status === 'fulfilled' ? entry.value : null,
      error: entry.status === 'rejected' ? (entry.reason?.message || 'Unable to fit model') : null,
    }));

    renderTable();
  }

  function renderTable() {
    const confPct = Math.round((1 - st.alpha) * 1000) / 10;
    const tiPct = Math.round(st.tiProportion * 100);

    const rowsHtml = st.results
      .map((item) => {
        const r = item.response;
        const tfLbl = formatTransformLabel(item.config?.transform);
        const tfPill = tfLbl ? ` <span class="glass-badge badge-violet">${escapeHtml(tfLbl)}</span>` : '';

        if (!item.ok || !item.data) {
          return `
            <tr>
              <td><strong>${escapeHtml(r.id)}: ${escapeHtml(r.name)}</strong>${tfPill}</td>
              <td>${escapeHtml(r.units || '—')}</td>
              <td colspan="11" class="text-muted text-xs">⚠ ${escapeHtml(item.error || 'Model unavailable')}</td>
            </tr>
          `;
        }

        const p = item.data;
        return `
          <tr>
            <td><strong>${escapeHtml(r.id)}: ${escapeHtml(r.name)}</strong>${tfPill}</td>
            <td>${escapeHtml(r.units || '—')}</td>
            <td class="num"><strong>${formatNum(p.predicted_mean, 4)}</strong></td>
            <td class="num">${formatNum(p.predicted_median, 4)}</td>
            <td class="num">${formatNum(p.std_dev, 4)}</td>
            <td class="num">${formatNum(p.se_mean, 4)}</td>
            <td class="num">${formatNum(p.se_pred, 4)}</td>
            <td class="num">${formatNum(p.ci_low, 4)}</td>
            <td class="num">${formatNum(p.ci_high, 4)}</td>
            <td class="num" style="color:var(--accent-primary);font-weight:600;">${formatNum(p.pi_low, 4)}</td>
            <td class="num" style="color:var(--accent-primary);font-weight:600;">${formatNum(p.pi_high, 4)}</td>
            <td class="num">${formatNum(p.ti_low, 4)}</td>
            <td class="num">${formatNum(p.ti_high, 4)}</td>
          </tr>
        `;
      })
      .join('');

    const factorSummary = design.factors
      .map((f, i) => {
        const v = ctx.state.heldValues?.[i];
        return `${f.id}=${isNumericFactor(f) ? formatNum(v, 3) : String(v ?? '')}${f.units ? ' ' + f.units : ''}`;
      })
      .join(' · ');

    resultsHost.innerHTML = `
      <section class="scientific-surface">
        <div class="table-toolbar">
          <div class="flex items-center gap-2 flex-wrap">
            <span class="scientific-surface-title">${escapeHtml(t('post.pointPredTitle'))}</span>
            <span class="glass-badge badge-info">Two-sided · ${confPct}% Confidence · n = ${st.nConfirm} · P = ${tiPct}%</span>
          </div>
          <button type="button" class="glass-btn glass-btn-sm" id="pp-copy-table-btn">
            📋 ${escapeHtml(t('anova.copyTable'))}
          </button>
        </div>
        <div class="stat-table-wrap">
          <table class="stat-table" id="pp-results-table">
            <thead>
              <tr>
                <th>${escapeHtml(t('common.response'))}</th>
                <th>${escapeHtml(t('wizard.units'))}</th>
                <th class="num">${escapeHtml(t('post.predMean'))}</th>
                <th class="num">${escapeHtml(t('post.predMedian'))}</th>
                <th class="num">${escapeHtml(t('anova.stdDev'))}</th>
                <th class="num">${escapeHtml(t('post.seMean'))}</th>
                <th class="num">${escapeHtml(t('post.sePred'))}</th>
                <th class="num">${confPct}% CI Low</th>
                <th class="num">${confPct}% CI High</th>
                <th class="num">${confPct}% PI Low</th>
                <th class="num">${confPct}% PI High</th>
                <th class="num">${confPct}%/${tiPct}% TI Low</th>
                <th class="num">${confPct}%/${tiPct}% TI High</th>
              </tr>
            </thead>
            <tbody>${rowsHtml}</tbody>
          </table>
        </div>
        <div class="equation-note">
          <strong>Settings:</strong> ${escapeHtml(factorSummary)} &nbsp;|&nbsp;
          CI = Confidence Interval for population mean; PI = Prediction Interval for mean of n = ${st.nConfirm} confirmation run(s);
          TI = Tolerance Interval covering ${tiPct}% of population with ${confPct}% confidence.
        </div>
      </section>
    `;

    resultsHost.querySelector('#pp-copy-table-btn')?.addEventListener('click', async () => {
      try {
        await copyTableHtml(resultsHost.querySelector('#pp-results-table'));
        ctx.toast(t('anova.copied'), 'good');
      } catch (err) {
        ctx.toast(err.message || 'Copy failed', 'error');
      }
    });
  }

  const unsubscribeHeld = ctx.onHeldValuesChange((nextVals) => {
    if (destroyed) return;
    syncFactorStripDom(factorStrip, design, nextVals);
    scheduleCompute(70);
  });

  computePredictions();

  return () => {
    destroyed = true;
    if (debounceTimer) clearTimeout(debounceTimer);
    if (typeof unsubscribeHeld === 'function') unsubscribeHeld();
  };
}

/* ==========================================================================
   2. Confirmation Runs Validation View
   ========================================================================== */

export function renderConfirmation(container, ctx) {
  const { state } = ctx;
  const design = state.design;

  if (!design || !design.factors?.length || !design.responses?.length) {
    container.innerHTML = `
      <div class="stage-content">
        <div class="glass-card empty-state">
          <h3 class="empty-state-title">${escapeHtml(t('post.confirmTitle'))}</h3>
          <p>${escapeHtml(t('app.noDesign'))}</p>
          <button type="button" class="glass-btn-primary" data-action="go-wizard">${escapeHtml(t('ribbon.newDesign'))}</button>
        </div>
      </div>
    `;
    container.querySelector('[data-action="go-wizard"]')?.addEventListener('click', () => ctx.navigate('wizard'));
    return () => {};
  }

  const st = getConfirmState(design);
  const hasOpt = Array.isArray(state.lastOptSolutions) && state.lastOptSolutions.length > 0;
  let destroyed = false;
  let refSeq = 0;
  let debounceTimer = null;

  container.innerHTML = `
    <div class="stage-content" data-view="confirmation">
      <div class="view-header">
        <div>
          <h1 class="view-title">${escapeHtml(t('post.confirmTitle'))}</h1>
          <p class="view-subtitle">${escapeHtml(t('post.confirmSubtitle'))}</p>
        </div>
        <div class="view-actions">
          <button
            type="button"
            class="glass-btn ${hasOpt ? 'glass-btn-success' : ''}"
            id="conf-load-opt-btn"
            ${hasOpt ? '' : 'disabled title="Run Numerical Optimization first to unlock Solution #1"'}
          >
            ★ ${state.lang === 'th' ? 'โหลดสภาวะเหมาะสม #1' : 'Load Optimal Solution #1'}
          </button>
          <button type="button" class="glass-btn" id="conf-reset-center-btn">
            ⌖ ${escapeHtml(t('dock.resetCenter'))}
          </button>
          <label class="glass-pill" style="gap:6px;padding:3px 10px;">
            <span class="text-xs text-muted">α</span>
            <select id="conf-alpha" class="glass-select sm" style="width:auto;min-height:22px;padding:1px 22px 1px 6px;">
              <option value="0.01" ${Math.abs(st.alpha - 0.01) < 1e-4 ? 'selected' : ''}>0.01 (99% PI)</option>
              <option value="0.05" ${Math.abs(st.alpha - 0.05) < 1e-4 ? 'selected' : ''}>0.05 (95% PI)</option>
              <option value="0.10" ${Math.abs(st.alpha - 0.10) < 1e-4 ? 'selected' : ''}>0.10 (90% PI)</option>
            </select>
          </label>
        </div>
      </div>

      <!-- Factor Setting Banner -->
      <section class="glass-card p-4 flex-col gap-3">
        <div class="flex items-center justify-between flex-wrap gap-2">
          <span class="scientific-surface-title">
            🎛 ${escapeHtml(t('post.factorSettings'))}
            <span class="glass-badge badge-info">${state.lang === 'th' ? 'ซิงก์กับ Factors Tool' : 'Synced with Factors Tool'}</span>
          </span>
          <span class="text-xs text-muted">
            ${state.lang === 'th' ? 'ใช้สภาวะเดียวกับที่ทำการทดลองยืนยันผลจริงในห้องปฏิบัติการ' : 'Set factors to the exact verification test point run in the lab'}
          </span>
        </div>
        <div class="form-grid" id="conf-factor-strip" style="grid-template-columns:repeat(auto-fill, minmax(200px, 1fr));">
          ${renderFactorStripHtml(design, ctx.state.heldValues, 'conf')}
        </div>
      </section>

      <!-- Per-Response Confirmation Observations Entry -->
      <section class="scientific-surface">
        <div class="scientific-surface-header">
          <h2 class="scientific-surface-title">
            🧪 ${escapeHtml(t('post.observedRuns'))}
          </h2>
          <div class="flex items-center gap-2 flex-wrap">
            <button type="button" class="glass-btn glass-btn-sm" id="conf-simulate-btn" title="Populate 3 realistic demo confirmation runs near each response's predicted mean">
              ✨ ${state.lang === 'th' ? 'จำลองผลทดลองใกล้ค่าทำนาย' : 'Simulate Near-Predicted Runs'}
            </button>
            <button type="button" class="glass-btn glass-btn-sm" id="conf-clear-btn">
              ✕ ${escapeHtml(t('common.reset'))}
            </button>
            <button type="button" class="glass-btn-primary glass-btn-sm" id="conf-eval-btn" style="height:30px;">
              ✓ ${escapeHtml(t('post.evaluateConfirm'))}
            </button>
          </div>
        </div>
        <div class="scientific-surface-body flex-col gap-3" id="conf-inputs-body"></div>
      </section>

      <!-- PASS / FAIL Verdict Cards & Table -->
      <div id="conf-verdicts-host" class="flex-col gap-3"></div>
    </div>
  `;

  const factorStrip = container.querySelector('#conf-factor-strip');
  const inputsBody = container.querySelector('#conf-inputs-body');
  const verdictsHost = container.querySelector('#conf-verdicts-host');
  const alphaSel = container.querySelector('#conf-alpha');
  const evalBtn = container.querySelector('#conf-eval-btn');

  function renderObservationInputs() {
    const confPct = Math.round((1 - st.alpha) * 100);
    inputsBody.innerHTML = design.responses
      .map((r, rIdx) => {
        const ref = st.refPredictions[rIdx];
        const rawText = st.inputsByResp[rIdx] ?? '';
        const parsed = parseObservedInput(rawText);
        const meanPreview = parsed.length
          ? parsed.reduce((a, b) => a + b, 0) / parsed.length
          : null;

        let refBadge = `<span class="text-xs text-muted">Loading prediction...</span>`;
        let placeholder = t('post.observedPlaceholder');
        if (ref && ref.ok && ref.data) {
          const pm = ref.data.predicted_mean;
          const sd = Math.max(1e-4, Number(ref.data.std_dev) || 0.25);
          refBadge = `
            <span class="glass-badge badge-info">
              Pred Mean: ${formatNum(pm, 3)}${r.units ? ' ' + escapeHtml(r.units) : ''}
              &nbsp;|&nbsp; ${confPct}% PI (n=1): [${formatNum(ref.data.pi_low, 3)}, ${formatNum(ref.data.pi_high, 3)}]
            </span>
          `;
          placeholder = `e.g. ${formatNum(pm - 0.25 * sd, 2)}, ${formatNum(pm + 0.15 * sd, 2)}, ${formatNum(pm + 0.05 * sd, 2)}`;
        } else if (ref && !ref.ok) {
          refBadge = `<span class="glass-badge badge-warn">⚠ ${escapeHtml(ref.error || 'Model unavailable')}</span>`;
        }

        const parsedPill = parsed.length
          ? `<span class="glass-badge badge-good" data-parsed-pill="${rIdx}">n = ${parsed.length} · Mean = ${formatNum(meanPreview, 3)}</span>`
          : `<span class="glass-badge badge-neutral" data-parsed-pill="${rIdx}">n = 0</span>`;

        return `
          <div class="glass-card p-3 flex-col gap-2" data-resp-card="${rIdx}">
            <div class="flex items-center justify-between flex-wrap gap-2">
              <div class="flex items-center gap-2 flex-wrap">
                <span class="factor-control-code" style="background:var(--accent-emerald-soft);color:var(--accent-emerald);">${escapeHtml(r.id)}</span>
                <strong>${escapeHtml(r.name)}</strong>
                ${r.units ? `<span class="text-xs text-muted">(${escapeHtml(r.units)})</span>` : ''}
                ${refBadge}
              </div>
              ${parsedPill}
            </div>
            <input
              type="text"
              class="glass-input num"
              data-obs-input="${rIdx}"
              value="${escapeHtml(rawText)}"
              placeholder="${escapeHtml(placeholder)}"
            />
          </div>
        `;
      })
      .join('');
  }

  inputsBody.addEventListener('input', (ev) => {
    const inp = ev.target.closest('[data-obs-input]');
    if (!inp) return;
    const rIdx = Number(inp.dataset.obsInput);
    st.inputsByResp[rIdx] = inp.value;
    const parsed = parseObservedInput(inp.value);
    const pill = inputsBody.querySelector(`[data-parsed-pill="${rIdx}"]`);
    if (pill) {
      if (parsed.length > 0) {
        const mean = parsed.reduce((a, b) => a + b, 0) / parsed.length;
        pill.className = 'glass-badge badge-good';
        pill.textContent = `n = ${parsed.length} · Mean = ${formatNum(mean, 3)}`;
      } else {
        pill.className = 'glass-badge badge-neutral';
        pill.textContent = 'n = 0';
      }
    }
  });

  async function refreshReferencePredictions() {
    const mySeq = ++refSeq;
    const factorValues = ctx.state.heldValues?.length === design.factors.length
      ? ctx.state.heldValues
      : defaultCenterValues(design);

    const settled = await Promise.allSettled(
      design.responses.map((_, rIdx) =>
        api.pointPrediction({
          table: design,
          config: ctx.getAnalysisConfig(rIdx),
          factor_values: factorValues,
          n_confirm: 1,
          alpha: st.alpha,
          ti_proportion: 0.99,
        })
      )
    );
    if (destroyed || mySeq !== refSeq) return;

    st.refPredictions = settled.map((entry) => ({
      ok: entry.status === 'fulfilled',
      data: entry.status === 'fulfilled' ? entry.value : null,
      error: entry.status === 'rejected' ? (entry.reason?.message || 'Unable to fit model') : null,
    }));
    renderObservationInputs();
  }

  function renderVerdicts() {
    if (!st.results || st.results.length === 0) {
      verdictsHost.innerHTML = '';
      return;
    }

    const confPct = Math.round((1 - st.alpha) * 100);
    const evaluated = st.results.filter((r) => r.ok && r.data);
    const passedCount = evaluated.filter((r) => r.data.passed).length;
    const allPassed = evaluated.length > 0 && passedCount === evaluated.length;

    const summaryBanner =
      evaluated.length > 0
        ? `
          <div class="${allPassed ? 'alert-good' : 'alert-critical'}">
            <span class="alert-icon">${allPassed ? '✓' : '✖'}</span>
            <div class="alert-content">
              <div class="alert-title">
                ${allPassed
                  ? state.lang === 'th'
                    ? `ผ่านการยืนยันทั้งหมด (${passedCount}/${evaluated.length} ผลตอบสนอง)`
                    : `ALL RESPONSES CONFIRMED (${passedCount}/${evaluated.length} PASS)`
                  : state.lang === 'th'
                    ? `ยืนยันผลผ่าน ${passedCount} จาก ${evaluated.length} ผลตอบสนอง`
                    : `${passedCount} OF ${evaluated.length} RESPONSES CONFIRMED`}
              </div>
              <div class="alert-body text-xs">
                ${allPassed
                  ? state.lang === 'th'
                    ? 'ค่าเฉลี่ยจากการทดลองยืนยันทุกตัวแปรตกอยู่ในช่วงทำนาย (Prediction Interval) — แบบจำลองมีความน่าเชื่อถือสูง'
                    : 'Every observed confirmation mean lies within its two-sided Prediction Interval — the fitted model is validated.'
                  : state.lang === 'th'
                    ? 'พบผลตอบสนองที่อยู่นอกช่วงทำนาย กรุณาตรวจสอบสภาวะการทดลองหรือปรับปรุงแบบจำลอง'
                    : 'One or more confirmation means fell outside the Prediction Interval. Verify process stability or refine the model.'}
              </div>
            </div>
          </div>
        `
        : '';

    const cardsHtml = st.results
      .map((item) => {
        const r = item.response;
        if (!item.ok || !item.data) {
          return `
            <article class="glass-card p-4">
              <div class="flex items-center justify-between gap-2 mb-2">
                <strong>${escapeHtml(r.id)}: ${escapeHtml(r.name)}</strong>
                <span class="glass-badge badge-warn">Error</span>
              </div>
              <p class="text-xs text-muted" style="margin:0;">${escapeHtml(item.error || 'Confirmation failed')}</p>
            </article>
          `;
        }

        const res = item.data;
        const p = res.prediction;
        const pass = Boolean(res.passed);
        const msg = state.lang === 'th' ? res.message_th || res.message_en : res.message_en || res.message_th;

        // Compute normalized position on visual PI bar
        const piLow = Number(p.pi_low);
        const piHigh = Number(p.pi_high);
        const predMean = Number(p.predicted_mean);
        const obsMean = Number(res.data_mean);
        const piSpan = Math.max(1e-9, piHigh - piLow);
        const axisMin = Math.min(piLow, obsMean) - piSpan * 0.25;
        const axisMax = Math.max(piHigh, obsMean) + piSpan * 0.25;
        const axisSpan = Math.max(1e-9, axisMax - axisMin);
        const pctOf = (v) => Math.max(2, Math.min(98, ((v - axisMin) / axisSpan) * 100));

        const leftPi = pctOf(piLow);
        const rightPi = pctOf(piHigh);
        const predPos = pctOf(predMean);
        const obsPos = pctOf(obsMean);
        const accentColor = pass ? 'var(--accent-emerald)' : 'var(--accent-crimson)';

        return `
          <article class="glass-card p-4 flex-col gap-3" style="border-color:${pass ? 'var(--accent-emerald-border)' : 'var(--accent-crimson-border)'};border-left:4px solid ${accentColor};">
            <div class="flex items-center justify-between flex-wrap gap-2">
              <div class="flex items-center gap-2">
                <span class="factor-control-code" style="background:var(--accent-emerald-soft);color:var(--accent-emerald);">${escapeHtml(r.id)}</span>
                <h3 style="margin:0;font-size:var(--text-base);font-weight:700;">
                  ${escapeHtml(r.name)}${r.units ? ` <span class="text-xs text-muted">(${escapeHtml(r.units)})</span>` : ''}
                </h3>
              </div>
              <span class="glass-badge ${pass ? 'badge-good' : 'badge-critical'}" style="font-size:var(--text-xs);padding:4px 12px;font-weight:700;">
                ${pass ? '✓ PASS · CONFIRMED' : '✖ FAIL · OUTSIDE PI'}
              </span>
            </div>

            <!-- Visual Prediction Interval Range Bar -->
            <div style="padding:8px 4px 2px;">
              <div style="position:relative;height:24px;display:flex;align-items:center;">
                <div style="position:absolute;left:0;right:0;height:6px;border-radius:999px;background:var(--sci-border);"></div>
                <div style="position:absolute;left:${leftPi.toFixed(1)}%;width:${Math.max(2, rightPi - leftPi).toFixed(1)}%;height:10px;border-radius:999px;background:var(--accent-primary-soft);border:1.5px solid var(--accent-primary);"></div>
                <div title="Predicted Mean: ${formatNum(predMean, 4)}" style="position:absolute;left:${predPos.toFixed(1)}%;transform:translateX(-50%);width:2px;height:16px;background:var(--accent-primary);"></div>
                <div title="Observed Data Mean: ${formatNum(obsMean, 4)}" style="position:absolute;left:${obsPos.toFixed(1)}%;transform:translateX(-50%) rotate(45deg);width:12px;height:12px;border-radius:2px;background:${accentColor};border:2px solid #ffffff;box-shadow:0 2px 6px rgba(0,0,0,0.28);"></div>
              </div>
              <div class="flex justify-between text-xs mono text-muted" style="margin-top:2px;">
                <span>${confPct}% PI Low: ${formatNum(piLow, 3)}</span>
                <span>Pred: ${formatNum(predMean, 3)}</span>
                <span>${confPct}% PI High: ${formatNum(piHigh, 3)}</span>
              </div>
            </div>

            <div class="kpi-grid" style="grid-template-columns:repeat(auto-fit, minmax(115px, 1fr));gap:8px;">
              <div class="factor-control-card">
                <span class="kpi-label">${escapeHtml(t('post.dataMean'))}</span>
                <span class="mono" style="font-size:1.05rem;font-weight:700;color:${accentColor};">${formatNum(res.data_mean, 4)}</span>
              </div>
              <div class="factor-control-card">
                <span class="kpi-label">${escapeHtml(t('post.predMean'))}</span>
                <span class="mono" style="font-size:1.05rem;font-weight:700;">${formatNum(p.predicted_mean, 4)}</span>
              </div>
              <div class="factor-control-card">
                <span class="kpi-label">${confPct}% PI</span>
                <span class="mono text-xs" style="font-weight:600;">[${formatNum(p.pi_low, 3)}, ${formatNum(p.pi_high, 3)}]</span>
              </div>
              <div class="factor-control-card">
                <span class="kpi-label">n / Data SD</span>
                <span class="mono text-xs" style="font-weight:600;">n = ${res.n_runs} · SD = ${formatNum(res.data_std_dev, 3)}</span>
              </div>
            </div>

            <div class="text-xs" style="color:var(--text-secondary);line-height:1.45;">
              ${escapeHtml(msg)}
            </div>
          </article>
        `;
      })
      .join('');

    const tableRows = evaluated
      .map((item) => {
        const r = item.response;
        const res = item.data;
        const p = res.prediction;
        return `
          <tr>
            <td><strong>${escapeHtml(r.id)}: ${escapeHtml(r.name)}</strong></td>
            <td>${escapeHtml(r.units || '—')}</td>
            <td class="num">${formatNum(p.predicted_mean, 4)}</td>
            <td class="num">${formatNum(p.predicted_median, 4)}</td>
            <td class="num">${formatNum(p.std_dev, 4)}</td>
            <td class="num">${res.n_runs}</td>
            <td class="num">${formatNum(p.se_pred, 4)}</td>
            <td class="num">${formatNum(p.pi_low, 4)}</td>
            <td class="num"><strong>${formatNum(res.data_mean, 4)}</strong></td>
            <td class="num">${formatNum(p.pi_high, 4)}</td>
            <td>
              <span class="glass-badge ${res.passed ? 'badge-good' : 'badge-critical'}">
                ${res.passed ? 'PASS' : 'FAIL'}
              </span>
            </td>
          </tr>
        `;
      })
      .join('');

    verdictsHost.innerHTML = `
      ${summaryBanner}
      <div class="two-col">${cardsHtml}</div>
      ${
        evaluated.length > 0
          ? `
            <section class="scientific-surface">
              <div class="table-toolbar">
                <span class="scientific-surface-title">Confirmation Report Table (Two-sided, α = ${st.alpha})</span>
                <button type="button" class="glass-btn glass-btn-sm" id="conf-copy-table-btn">
                  📋 ${escapeHtml(t('anova.copyTable'))}
                </button>
              </div>
              <div class="stat-table-wrap">
                <table class="stat-table" id="conf-summary-table">
                  <thead>
                    <tr>
                      <th>${escapeHtml(t('common.response'))}</th>
                      <th>${escapeHtml(t('wizard.units'))}</th>
                      <th class="num">${escapeHtml(t('post.predMean'))}</th>
                      <th class="num">${escapeHtml(t('post.predMedian'))}</th>
                      <th class="num">${escapeHtml(t('anova.stdDev'))}</th>
                      <th class="num">n</th>
                      <th class="num">${escapeHtml(t('post.sePred'))}</th>
                      <th class="num">${confPct}% PI Low</th>
                      <th class="num">${escapeHtml(t('post.dataMean'))}</th>
                      <th class="num">${confPct}% PI High</th>
                      <th>Verdict</th>
                    </tr>
                  </thead>
                  <tbody>${tableRows}</tbody>
                </table>
              </div>
            </section>
          `
          : ''
      }
    `;

    verdictsHost.querySelector('#conf-copy-table-btn')?.addEventListener('click', async () => {
      try {
        await copyTableHtml(verdictsHost.querySelector('#conf-summary-table'));
        ctx.toast(t('anova.copied'), 'good');
      } catch (err) {
        ctx.toast(err.message || 'Copy failed', 'error');
      }
    });
  }

  async function evaluateAllConfirmations() {
    const factorValues = ctx.state.heldValues?.length === design.factors.length
      ? ctx.state.heldValues
      : defaultCenterValues(design);

    const targets = [];
    design.responses.forEach((r, rIdx) => {
      const obs = parseObservedInput(st.inputsByResp[rIdx]);
      if (obs.length > 0) {
        targets.push({ rIdx, response: r, obs });
      }
    });

    if (targets.length === 0) {
      ctx.toast('Enter at least one observed confirmation value (or click "Simulate Near-Predicted Runs").', 'warn');
      return;
    }

    evalBtn.disabled = true;
    try {
      const t0 = performance.now();
      const settled = await Promise.allSettled(
        targets.map((item) =>
          api.evaluateConfirmation({
            table: design,
            config: ctx.getAnalysisConfig(item.rIdx),
            factor_values: factorValues,
            observed_runs: item.obs,
            alpha: st.alpha,
          })
        )
      );
      if (typeof ctx.recordLatency === 'function') {
        ctx.recordLatency(performance.now() - t0);
      }
      if (destroyed) return;

      st.results = settled.map((entry, i) => ({
        respIdx: targets[i].rIdx,
        response: targets[i].response,
        ok: entry.status === 'fulfilled',
        data: entry.status === 'fulfilled' ? entry.value : null,
        error: entry.status === 'rejected' ? (entry.reason?.message || 'Confirmation evaluation failed') : null,
      }));

      renderVerdicts();

      const okList = st.results.filter((x) => x.ok && x.data);
      const passed = okList.filter((x) => x.data.passed).length;
      if (okList.length > 0) {
        ctx.toast(
          `Confirmation evaluated: ${passed}/${okList.length} response${okList.length > 1 ? 's' : ''} PASSED.`,
          passed === okList.length ? 'good' : 'warn'
        );
      }
    } finally {
      if (!destroyed) evalBtn.disabled = false;
    }
  }

  factorStrip.addEventListener('input', (ev) => {
    const inp = ev.target.closest('[data-factor-input]');
    if (!inp) return;
    const idx = Number(inp.dataset.factorInput);
    const f = design.factors[idx];
    const nextHeld = [...(ctx.state.heldValues || defaultCenterValues(design))];
    if (isNumericFactor(f)) {
      const v = Number(inp.value);
      if (!Number.isFinite(v)) return;
      nextHeld[idx] = v;
      const badge = factorStrip.querySelector(`[data-coded-badge="${idx}"]`);
      if (badge) badge.textContent = `x = ${formatCoded(codedOf(f, v))}`;
    } else {
      nextHeld[idx] = inp.value;
    }
    ctx.setHeldValues(nextHeld);
  });

  container.querySelector('#conf-load-opt-btn')?.addEventListener('click', () => {
    const top = ctx.state.lastOptSolutions?.[0];
    if (!top || !Array.isArray(top.factor_values)) return;
    ctx.setHeldValues(top.factor_values);
    syncFactorStripDom(factorStrip, design, ctx.state.heldValues);
    ctx.toast(`Loaded Optimal Solution #${top.rank} into Confirmation settings.`, 'good');
  });

  container.querySelector('#conf-reset-center-btn')?.addEventListener('click', () => {
    ctx.setHeldValues(defaultCenterValues(design));
    syncFactorStripDom(factorStrip, design, ctx.state.heldValues);
  });

  alphaSel.addEventListener('change', () => {
    st.alpha = Number(alphaSel.value) || 0.05;
    refreshReferencePredictions();
    if (st.results.length > 0) evaluateAllConfirmations();
  });

  container.querySelector('#conf-simulate-btn')?.addEventListener('click', async () => {
    if (st.refPredictions.length !== design.responses.length) {
      await refreshReferencePredictions();
    }
    const offsets = [-0.32, 0.14, 0.24];
    let filled = 0;
    design.responses.forEach((_, rIdx) => {
      const ref = st.refPredictions[rIdx];
      if (!ref || !ref.ok || !ref.data) return;
      const mean = Number(ref.data.predicted_mean);
      const sd = Math.max(Math.abs(mean) * 0.005, Number(ref.data.std_dev) || 0.5);
      const dec = Math.abs(mean) >= 500 ? 1 : Math.abs(mean) >= 10 ? 2 : 3;
      const runs = offsets.map((k) => {
        const jitter = (Math.random() - 0.5) * 0.25 * sd;
        return (mean + k * sd + jitter).toFixed(dec);
      });
      st.inputsByResp[rIdx] = runs.join(', ');
      filled += 1;
    });
    renderObservationInputs();
    if (filled > 0) {
      ctx.toast('Simulated 3 realistic near-predicted confirmation runs per response.', 'info');
    } else {
      ctx.toast('Could not simulate runs — no fitted response models available.', 'warn');
    }
  });

  container.querySelector('#conf-clear-btn')?.addEventListener('click', () => {
    st.inputsByResp = design.responses.map(() => '');
    st.results = [];
    renderObservationInputs();
    renderVerdicts();
  });

  evalBtn.addEventListener('click', () => evaluateAllConfirmations());

  const unsubscribeHeld = ctx.onHeldValuesChange((nextVals) => {
    if (destroyed) return;
    syncFactorStripDom(factorStrip, design, nextVals);
    if (debounceTimer) clearTimeout(debounceTimer);
    debounceTimer = setTimeout(() => {
      if (!destroyed) refreshReferencePredictions();
    }, 80);
  });

  renderObservationInputs();
  renderVerdicts();
  refreshReferencePredictions();

  return () => {
    destroyed = true;
    if (debounceTimer) clearTimeout(debounceTimer);
    if (typeof unsubscribeHeld === 'function') unsubscribeHeld();
  };
}

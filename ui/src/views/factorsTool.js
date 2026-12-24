/**
 * LuminaDOE — Right-Side Real-Optical Liquid Glass Factors Tool Dock
 * Matches Design-Expert's iconic real-time Factors Tool for slicing graphs,
 * contours, 3D surfaces, desirability plots, and point predictions.
 * Zero dependencies, ES2022.
 *
 * Exports:
 *   - renderFactorsTool(container, ctx)
 */

import { formatNum, getLang, t } from '../i18n.js';

function bi(en, th) {
  return getLang() === 'th' ? th : en;
}

function escapeHtml(str) {
  return String(str ?? '')
    .replace(/&/g, '&amp;')
    .replace(/</g, '&lt;')
    .replace(/>/g, '&gt;')
    .replace(/"/g, '&quot;')
    .replace(/'/g, '&#39;');
}

function isNumericFactor(f) {
  return String(f?.type || '').toLowerCase() !== 'categoric';
}

function clamp(v, min, max) {
  return v < min ? min : v > max ? max : v;
}

function computeCoded(f, actual) {
  const low = Number(f.low);
  const high = Number(f.high);
  const mid = 0.5 * (low + high);
  const half = 0.5 * (high - low);
  if (!Number.isFinite(actual) || !Number.isFinite(half) || Math.abs(half) < 1e-15) {
    return 0;
  }
  return (actual - mid) / half;
}

function formatCodedBadge(coded) {
  if (!Number.isFinite(coded)) return 'x = 0.00';
  const cleaned = Math.abs(coded) < 0.0005 ? 0 : coded;
  const sign = cleaned > 0 ? '+' : '';
  return `x = ${sign}${cleaned.toFixed(2)}`;
}

function codedBadgeClass(coded) {
  if (!Number.isFinite(coded)) return 'badge-neutral';
  if (Math.abs(coded) < 0.005) return 'badge-good';
  if (Math.abs(coded) > 1.005) return 'badge-warn';
  return 'badge-primary';
}

function formatSliderActual(val, f) {
  if (!Number.isFinite(val)) return '';
  const span = Math.abs(Number(f.high) - Number(f.low));
  const decimals = span >= 100 ? 2 : span >= 10 ? 3 : span >= 1 ? 4 : 5;
  return formatNum(val, decimals, { trimZeros: true, fixed: true });
}

function defaultHeldValues(factors) {
  return (factors || []).map((f) => {
    if (isNumericFactor(f)) {
      const low = Number(f.low);
      const high = Number(f.high);
      return Number.isFinite(low) && Number.isFinite(high) ? 0.5 * (low + high) : 0;
    }
    return f.levels?.[0] ?? '';
  });
}

function normalizeHeldValues(factors, held) {
  const defaults = defaultHeldValues(factors);
  if (!Array.isArray(held) || held.length !== factors.length) {
    return defaults;
  }
  return factors.map((f, i) => {
    const v = held[i];
    if (isNumericFactor(f)) {
      const n = Number(v);
      return Number.isFinite(n) ? n : defaults[i];
    }
    const levels = f.levels || [];
    if (levels.includes(String(v))) return String(v);
    return defaults[i];
  });
}

function getPreferredOptSolution(state) {
  const sols = state?.lastOptSolutions;
  if (!Array.isArray(sols) || sols.length === 0) return null;
  return sols.find((s) => s && s.selected) || sols[0];
}

function getActiveAxisRole(state, factorIdx) {
  const roles = state?.activeAxisRoles;
  if (roles && typeof roles === 'object') {
    const direct = roles[factorIdx] ?? roles[String(factorIdx)];
    if (typeof direct === 'string' && direct.trim()) {
      return direct.trim().toUpperCase();
    }
  }
  const axes = state?.activeAxes || state?.graphAxes || null;
  if (axes && typeof axes === 'object') {
    if (axes.x === factorIdx || axes.factorX === factorIdx || axes.factor_x === factorIdx) return 'X';
    if (axes.y === factorIdx || axes.factorY === factorIdx || axes.factor_y === factorIdx) return 'Y';
    if (axes.z === factorIdx || axes.factorZ === factorIdx || axes.factor_z === factorIdx) return 'Z';
  }
  if (state?.activeFactorX === factorIdx) return 'X';
  if (state?.activeFactorY === factorIdx) return 'Y';
  return null;
}

export function renderFactorsTool(container, ctx) {
  if (!container) return () => {};

  // Clean up any previous subscription attached to this dock container
  if (typeof container.__factorsToolCleanup === 'function') {
    try {
      container.__factorsToolCleanup();
    } catch {
      // ignore cleanup errors
    }
    container.__factorsToolCleanup = null;
  }

  const design = ctx.state?.design;
  const factors = design?.factors || [];

  if (!design || factors.length === 0) {
    container.innerHTML = `
      <div class="dock-header">
        <div>
          <h3 class="dock-title">🎛️ ${escapeHtml(t('dock.title'))}</h3>
          <div class="dock-subtitle">${escapeHtml(t('dock.subtitle'))}</div>
        </div>
      </div>
      <div class="dock-body">
        <div class="empty-state" style="padding:28px 12px;">
          <div style="font-size:1.5rem;opacity:0.7;">🎛️</div>
          <div class="text-xs text-muted">${escapeHtml(t('dock.empty'))}</div>
        </div>
      </div>
    `;
    return () => {};
  }

  let currentValues = normalizeHeldValues(factors, ctx.state?.heldValues);
  let isEmitting = false;

  const optSol = getPreferredOptSolution(ctx.state);
  const optDesirability =
    optSol && Number.isFinite(Number(optSol.overall_desirability))
      ? Number(optSol.overall_desirability)
      : null;

  container.innerHTML = `
    <div class="dock-header">
      <div>
        <h3 class="dock-title">🎛️ ${escapeHtml(t('dock.title'))}</h3>
        <div class="dock-subtitle">${escapeHtml(t('dock.subtitle'))}</div>
      </div>
      <span class="glass-badge badge-primary mono">${factors.length}</span>
    </div>

    <div class="dock-body">
      ${factors
        .map((f, idx) => {
          const axisRole = getActiveAxisRole(ctx.state, idx);
          const axisBadgeHtml = axisRole
            ? `<span class="glass-badge ${axisRole === 'X' ? 'badge-primary' : axisRole === 'Y' ? 'badge-violet' : 'badge-info'}" data-axis-badge="${idx}" style="padding:1px 6px;">${escapeHtml(
                axisRole === 'X'
                  ? t('dock.axisRoleX')
                  : axisRole === 'Y'
                    ? t('dock.axisRoleY')
                    : t('graphs.zAxis')
              )}</span>`
            : `<span data-axis-badge="${idx}" style="display:none;"></span>`;

          if (isNumericFactor(f)) {
            const low = Number(f.low);
            const high = Number(f.high);
            const mid = 0.5 * (low + high);
            const span = Math.abs(high - low);
            const step = span > 0 ? Number((span / 200).toPrecision(4)) : 0.01;
            const actual = Number(currentValues[idx]);
            const sliderVal = clamp(actual, Math.min(low, high), Math.max(low, high));
            const coded = computeCoded(f, actual);

            return `
              <div class="factor-control-card" data-factor-card="${idx}">
                <div class="factor-control-top">
                  <div class="factor-control-name" style="min-width:0;flex:1;">
                    <span class="factor-control-code">${escapeHtml(f.id)}</span>
                    <span class="truncate" title="${escapeHtml(f.name)}${f.units ? ` (${escapeHtml(f.units)})` : ''}">
                      ${escapeHtml(f.name)}${f.units ? ` <span class="text-muted">(${escapeHtml(f.units)})</span>` : ''}
                    </span>
                    ${axisBadgeHtml}
                  </div>
                  <span
                    class="glass-badge mono ${codedBadgeClass(coded)}"
                    data-coded-badge="${idx}"
                    title="${escapeHtml(t('dock.coded'))}"
                  >${escapeHtml(formatCodedBadge(coded))}</span>
                </div>

                <div class="flex items-center gap-2">
                  <input
                    type="number"
                    step="any"
                    class="glass-input sm num"
                    style="width:94px;flex-shrink:0;"
                    data-actual-input="${idx}"
                    value="${escapeHtml(formatSliderActual(actual, f))}"
                    aria-label="${escapeHtml(`${f.name} ${t('dock.actual')}`)}"
                  />
                  <input
                    type="range"
                    class="glass-range"
                    style="flex:1;min-width:0;"
                    min="${escapeHtml(Math.min(low, high))}"
                    max="${escapeHtml(Math.max(low, high))}"
                    step="${escapeHtml(step)}"
                    value="${escapeHtml(sliderVal)}"
                    data-range-slider="${idx}"
                    aria-label="${escapeHtml(f.name)}"
                  />
                </div>

                <div class="factor-bounds">
                  <span>${escapeHtml(formatNum(low, 3, { trimZeros: true }))} <span style="opacity:0.65;">(-1)</span></span>
                  <span>${escapeHtml(formatNum(mid, 3, { trimZeros: true }))} <span style="opacity:0.65;">(0)</span></span>
                  <span>${escapeHtml(formatNum(high, 3, { trimZeros: true }))} <span style="opacity:0.65;">(+1)</span></span>
                </div>
              </div>
            `;
          }

          // Categoric factor: crisp segmented pill buttons
          const levels = f.levels || [];
          const activeLevel = String(currentValues[idx] ?? levels[0] ?? '');
          return `
            <div class="factor-control-card" data-factor-card="${idx}">
              <div class="factor-control-top">
                <div class="factor-control-name" style="min-width:0;flex:1;">
                  <span class="factor-control-code">${escapeHtml(f.id)}</span>
                  <span class="truncate" title="${escapeHtml(f.name)}">
                    ${escapeHtml(f.name)}${f.units ? ` <span class="text-muted">(${escapeHtml(f.units)})</span>` : ''}
                  </span>
                  ${axisBadgeHtml}
                </div>
                <span class="glass-badge badge-violet" data-cat-readout="${idx}">${escapeHtml(activeLevel)}</span>
              </div>

              <div
                class="glass-segmented w-full"
                style="flex-wrap:wrap;border-radius:var(--radius-sm);justify-content:stretch;"
                role="radiogroup"
                aria-label="${escapeHtml(f.name)}"
                data-cat-group="${idx}"
              >
                ${levels
                  .map(
                    (lv) => `
                      <button
                        type="button"
                        class="glass-segmented-btn ${String(lv) === activeLevel ? 'active' : ''}"
                        style="flex:1 1 auto;"
                        data-cat-btn="${idx}"
                        data-cat-level="${escapeHtml(lv)}"
                        aria-pressed="${String(lv) === activeLevel ? 'true' : 'false'}"
                      >${escapeHtml(lv)}</button>
                    `
                  )
                  .join('')}
              </div>
            </div>
          `;
        })
        .join('')}
    </div>

    <div class="dock-footer">
      <div class="flex gap-2">
        <button type="button" class="glass-btn glass-btn-sm w-full" data-dock-action="center">
          <span>◎</span>
          <span>${escapeHtml(bi('Center (0)', 'จุดกลาง (0)'))}</span>
        </button>
        <button
          type="button"
          class="glass-btn-primary glass-btn-sm w-full"
          data-dock-action="optimum"
          ${optSol ? '' : 'disabled'}
          title="${escapeHtml(
            optSol
              ? bi('Snap all factors to Rank #1 Optimal Solution', 'ตั้งค่าปัจจัยทั้งหมดตามคำตอบที่ดีที่สุดอันดับ 1')
              : bi('Run Numerical Optimization first to enable', 'คำนวณ Numerical Optimization ก่อนเพื่อเปิดใช้งาน')
          )}"
        >
          <span>★</span>
          <span data-opt-btn-label>
            ${escapeHtml(
              optDesirability !== null
                ? `${bi('Optimum', 'ค่าเหมาะสม')} (${formatNum(optDesirability, 2)})`
                : bi('Use Optimum', 'ใช้ค่าเหมาะสม')
            )}
          </span>
        </button>
      </div>
    </div>
  `;

  function updateFactorDom(idx, val, skipInputEl = null) {
    const f = factors[idx];
    if (!f) return;
    if (isNumericFactor(f)) {
      const actual = Number(val);
      const low = Number(f.low);
      const high = Number(f.high);
      const coded = computeCoded(f, actual);

      const numInput = container.querySelector(`[data-actual-input="${idx}"]`);
      const slider = container.querySelector(`[data-range-slider="${idx}"]`);
      const badge = container.querySelector(`[data-coded-badge="${idx}"]`);

      if (numInput && numInput !== skipInputEl && document.activeElement !== numInput) {
        numInput.value = formatSliderActual(actual, f);
      }
      if (slider && slider !== skipInputEl) {
        slider.value = String(clamp(actual, Math.min(low, high), Math.max(low, high)));
      }
      if (badge) {
        badge.textContent = formatCodedBadge(coded);
        badge.className = `glass-badge mono ${codedBadgeClass(coded)}`;
      }
    } else {
      const strVal = String(val ?? '');
      const readout = container.querySelector(`[data-cat-readout="${idx}"]`);
      if (readout) readout.textContent = strVal;
      container.querySelectorAll(`[data-cat-btn="${idx}"]`).forEach((btn) => {
        const isAct = btn.getAttribute('data-cat-level') === strVal;
        btn.classList.toggle('active', isAct);
        btn.setAttribute('aria-pressed', isAct ? 'true' : 'false');
      });
    }
  }

  function refreshOptimumButton() {
    const btn = container.querySelector('[data-dock-action="optimum"]');
    const label = container.querySelector('[data-opt-btn-label]');
    const sol = getPreferredOptSolution(ctx.state);
    if (!btn) return;
    btn.disabled = !sol;
    if (label) {
      const dVal =
        sol && Number.isFinite(Number(sol.overall_desirability))
          ? Number(sol.overall_desirability)
          : null;
      label.textContent =
        dVal !== null
          ? `${bi('Optimum', 'ค่าเหมาะสม')} (${formatNum(dVal, 2)})`
          : bi('Use Optimum', 'ใช้ค่าเหมาะสม');
    }
  }

  function refreshAxisBadges() {
    factors.forEach((_, idx) => {
      const badge = container.querySelector(`[data-axis-badge="${idx}"]`);
      if (!badge) return;
      const role = getActiveAxisRole(ctx.state, idx);
      if (!role) {
        badge.style.display = 'none';
        badge.textContent = '';
      } else {
        badge.style.display = 'inline-flex';
        badge.className = `glass-badge ${
          role === 'X' ? 'badge-primary' : role === 'Y' ? 'badge-violet' : 'badge-info'
        }`;
        badge.style.padding = '1px 6px';
        badge.textContent =
          role === 'X'
            ? t('dock.axisRoleX')
            : role === 'Y'
              ? t('dock.axisRoleY')
              : t('graphs.zAxis');
      }
    });
  }

  function emitHeldValues(nextVals) {
    currentValues = nextVals.slice();
    isEmitting = true;
    try {
      ctx.setHeldValues?.(nextVals.slice());
    } finally {
      isEmitting = false;
    }
  }

  function syncFromExternal(nextVals) {
    if (isEmitting || !container.isConnected) return;
    const normalized = normalizeHeldValues(factors, nextVals ?? ctx.state?.heldValues);
    currentValues = normalized;
    for (let i = 0; i < factors.length; i++) {
      updateFactorDom(i, normalized[i], null);
    }
    refreshOptimumButton();
    refreshAxisBadges();
  }

  // Wire Numeric sliders and inputs
  factors.forEach((f, idx) => {
    if (isNumericFactor(f)) {
      const slider = container.querySelector(`[data-range-slider="${idx}"]`);
      const numInput = container.querySelector(`[data-actual-input="${idx}"]`);

      slider?.addEventListener('input', (e) => {
        const val = Number(e.target.value);
        if (!Number.isFinite(val)) return;
        const next = currentValues.slice();
        next[idx] = val;
        // Update paired numeric input even if previously focused, plus coded badge
        if (numInput) numInput.value = formatSliderActual(val, f);
        updateFactorDom(idx, val, slider);
        emitHeldValues(next);
      });

      numInput?.addEventListener('input', (e) => {
        const raw = e.target.value.trim();
        if (raw === '' || raw === '-' || raw === '.') return;
        const val = Number(raw);
        if (!Number.isFinite(val)) return;
        const next = currentValues.slice();
        next[idx] = val;
        updateFactorDom(idx, val, numInput);
        emitHeldValues(next);
      });

      numInput?.addEventListener('blur', () => {
        numInput.value = formatSliderActual(Number(currentValues[idx]), f);
      });
    } else {
      container.querySelectorAll(`[data-cat-btn="${idx}"]`).forEach((btn) => {
        btn.addEventListener('click', () => {
          const level = btn.getAttribute('data-cat-level');
          if (level === null) return;
          const next = currentValues.slice();
          next[idx] = level;
          updateFactorDom(idx, level, null);
          emitHeldValues(next);
        });
      });
    }
  });

  // Footer Quick Buttons: Center (0) and Use Optimum
  container.querySelector('[data-dock-action="center"]')?.addEventListener('click', () => {
    const centered = defaultHeldValues(factors);
    for (let i = 0; i < factors.length; i++) {
      const numInput = container.querySelector(`[data-actual-input="${i}"]`);
      if (numInput && isNumericFactor(factors[i])) {
        numInput.value = formatSliderActual(centered[i], factors[i]);
      }
      updateFactorDom(i, centered[i], null);
    }
    emitHeldValues(centered);
    ctx.toast?.(
      bi('Reset all factors to center (coded 0.00).', 'รีเซ็ตทุกปัจจัยสู่จุดศูนย์กลาง (0.00) แล้ว'),
      'info'
    );
  });

  container.querySelector('[data-dock-action="optimum"]')?.addEventListener('click', () => {
    const sol = getPreferredOptSolution(ctx.state);
    if (!sol || !Array.isArray(sol.factor_values)) return;
    const next = normalizeHeldValues(factors, sol.factor_values);
    for (let i = 0; i < factors.length; i++) {
      const numInput = container.querySelector(`[data-actual-input="${i}"]`);
      if (numInput && isNumericFactor(factors[i])) {
        numInput.value = formatSliderActual(next[i], factors[i]);
      }
      updateFactorDom(i, next[i], null);
    }
    emitHeldValues(next);
    ctx.toast?.(
      bi(
        `Applied optimal settings (D = ${formatNum(sol.overall_desirability, 3)}).`,
        `ตั้งค่าปัจจัยตามสภาวะเหมาะสมที่สุดแล้ว (D = ${formatNum(sol.overall_desirability, 3)})`
      ),
      'good'
    );
  });

  // Subscribe cleanly to external heldValues changes
  let unsubHeld = null;
  if (typeof ctx.onHeldValuesChange === 'function') {
    const ret = ctx.onHeldValuesChange((vals) => syncFromExternal(vals));
    if (typeof ret === 'function') unsubHeld = ret;
  }

  // Also listen to optional app-level CustomEvents for persistent dock sync
  const onHeldEvt = (e) => syncFromExternal(e?.detail?.heldValues ?? e?.detail);
  const onOptEvt = () => refreshOptimumButton();
  const onAxesEvt = () => refreshAxisBadges();
  window.addEventListener('luminadoe:held-values', onHeldEvt);
  window.addEventListener('luminadoe:opt-solutions', onOptEvt);
  window.addEventListener('luminadoe:axes-change', onAxesEvt);

  // Expose direct sync hook on container for main.js convenience
  container.__syncFactorsTool = syncFromExternal;

  const cleanup = () => {
    if (typeof unsubHeld === 'function') {
      try {
        unsubHeld();
      } catch {
        // ignore
      }
    }
    window.removeEventListener('luminadoe:held-values', onHeldEvt);
    window.removeEventListener('luminadoe:opt-solutions', onOptEvt);
    window.removeEventListener('luminadoe:axes-change', onAxesEvt);
    if (container.__syncFactorsTool === syncFromExternal) {
      delete container.__syncFactorsTool;
    }
  };

  container.__factorsToolCleanup = cleanup;
  return cleanup;
}

/**
 * LuminaDOE — Publication-Grade 2D Scientific SVG Charting Engine
 * Pure ES2022 + SVG DOM (Zero external dependencies)
 *
 * Tailored for Design-Expert DOE / ANOVA / RSM / Desirability visualization,
 * with crisp on-screen Light/Dark themes and solid-white 300/600 DPI PNG & Vector SVG export.
 */

import { downloadText, downloadBase64 } from '../api.js';

const SVG_NS = 'http://www.w3.org/2000/svg';
const XLINK_NS = 'http://www.w3.org/1999/xlink';
const FONT_STACK =
  '-apple-system, BlinkMacSystemFont, "Segoe UI", "Inter", Roboto, "Noto Sans Thai", Helvetica, Arial, sans-serif';

let _uidCounter = 1;
function uid(prefix = 'svg2d') {
  _uidCounter += 1;
  return `${prefix}-${_uidCounter}`;
}

// ============================================================================
// 1. Defensive Value Normalizers & Formatters
// ============================================================================

function isFiniteNum(v) {
  return typeof v === 'number' && Number.isFinite(v);
}

function clamp(v, lo, hi) {
  return Math.max(lo, Math.min(hi, v));
}

function escapeHtml(str) {
  return String(str ?? '')
    .replace(/&/g, '&amp;')
    .replace(/</g, '&lt;')
    .replace(/>/g, '&gt;')
    .replace(/"/g, '&quot;');
}

function unwrapFactorValue(v) {
  if (v === null || v === undefined) return '';
  if (typeof v === 'number' || typeof v === 'string') return v;
  if (typeof v === 'object') {
    if ('Numeric' in v) return v.Numeric;
    if ('Categoric' in v) return v.Categoric;
    if ('value' in v) return v.value;
    if (v.type === 'Numeric' && 'val' in v) return v.val;
    if (v.type === 'Categoric' && 'val' in v) return v.val;
  }
  return String(v);
}

function normalizeGoalKind(goal) {
  if (!goal) return { kind: 'InRange', target: null };
  if (typeof goal === 'string') return { kind: goal, target: null };
  if (typeof goal === 'object') {
    if ('Target' in goal) return { kind: 'Target', target: Number(goal.Target) };
    if ('EqualTo' in goal) return { kind: 'EqualTo', target: Number(goal.EqualTo) };
    const k = goal.type ?? goal.kind ?? 'InRange';
    const tgt = goal.target ?? goal.value ?? null;
    return { kind: String(k), target: isFiniteNum(Number(tgt)) && tgt !== null ? Number(tgt) : null };
  }
  return { kind: 'InRange', target: null };
}

function formatTransformSpec(spec) {
  if (!spec) return 'None';
  if (typeof spec === 'string') return spec;
  const t = spec.type ?? spec.kind ?? 'None';
  const k = isFiniteNum(spec.k) && Math.abs(spec.k) > 1e-12 ? ` (k=${formatNum(spec.k, 3)})` : '';
  switch (t) {
    case 'None':
      return 'None';
    case 'Sqrt':
      return `Square Root (λ=0.5)${k}`;
    case 'NaturalLog':
      return `Natural Log (λ=0)${k}`;
    case 'Log10':
      return `Base-10 Log (λ=0)${k}`;
    case 'InverseSqrt':
      return `Inverse Sqrt (λ=-0.5)${k}`;
    case 'Inverse':
      return `Inverse (λ=-1)${k}`;
    case 'Power':
      return `Power (λ=${formatNum(spec.lambda ?? 1, 2)})${k}`;
    case 'Logit':
      return 'Logit';
    case 'ArcSinSqrt':
      return `ArcSin Sqrt${k}`;
    default:
      return String(t);
  }
}

function formatNum(v, decimals = 3) {
  if (!isFiniteNum(v)) return '—';
  const abs = Math.abs(v);
  if (abs === 0) return '0';
  if (abs >= 1e6 || (abs > 0 && abs < 1e-3)) {
    return v.toExponential(Math.min(3, Math.max(1, decimals - 1)));
  }
  const fixed = v.toFixed(decimals);
  // Trim trailing fractional zeros cleanly while preserving readability
  if (fixed.includes('.')) {
    return fixed.replace(/\.?0+$/, '');
  }
  return fixed;
}

function formatTick(v, step = 1) {
  if (!isFiniteNum(v)) return '';
  if (Math.abs(v) < Math.abs(step) * 1e-9 || Math.abs(v) < 1e-13) return '0';
  const abs = Math.abs(v);
  if (abs >= 1e6 || (abs > 0 && abs < 1e-3)) {
    return v.toExponential(1).replace(/e\+?/, 'e');
  }
  const stepAbs = Math.abs(step);
  const dec = stepAbs > 0 ? Math.max(0, Math.min(6, Math.ceil(-Math.log10(stepAbs) - 1e-9))) : 2;
  const s = v.toFixed(dec);
  return dec > 0 ? s.replace(/\.?0+$/, '') : s;
}

function formatAxisLabel(id, name, units) {
  const parts = [];
  if (id && name && id !== name) parts.push(`${id}: ${name}`);
  else if (name) parts.push(name);
  else if (id) parts.push(id);
  const base = parts.join('');
  return units ? `${base} (${units})` : base;
}

function estimateTextWidth(str, fontSize = 11) {
  return String(str ?? '').length * fontSize * 0.58;
}

// ============================================================================
// 2. Scientific Math: Normal Quantile, Nice Scales, Interpolation, Marching Squares
// ============================================================================

/**
 * Peter Acklam's rational approximation for the inverse standard normal CDF Phi^-1(p).
 * Max relative error < 1.15e-9 across (0, 1).
 */
export function normInv(p) {
  if (!isFiniteNum(p) || p <= 0) return -6;
  if (p >= 1) return 6;
  if (p === 0.5) return 0;

  const a = [
    -3.969683028665376e1, 2.209460984245205e2, -2.759285104469687e2,
    1.383577518672690e2, -3.066479806614716e1, 2.506628277459239e0,
  ];
  const b = [
    -5.447609879822406e1, 1.615858368580409e2, -1.556989798598866e2,
    6.680131188771972e1, -1.328068155288572e1,
  ];
  const c = [
    -7.784894002430293e-3, -3.223964580411365e-1, -2.400758277161838e0,
    -2.549732539343734e0, 4.374664141464968e0, 2.938163982698783e0,
  ];
  const d = [
    7.784695709041462e-3, 3.224671290700398e-1, 2.445134137142996e0,
    3.754408661907416e0,
  ];

  const pLow = 0.02425;
  const pHigh = 1 - pLow;

  if (p < pLow) {
    const q = Math.sqrt(-2 * Math.log(p));
    return (
      (((((c[0] * q + c[1]) * q + c[2]) * q + c[3]) * q + c[4]) * q + c[5]) /
      ((((d[0] * q + d[1]) * q + d[2]) * q + d[3]) * q + 1)
    );
  }
  if (p <= pHigh) {
    const q = p - 0.5;
    const r = q * q;
    return (
      ((((((a[0] * r + a[1]) * r + a[2]) * r + a[3]) * r + a[4]) * r + a[5]) * q) /
      (((((b[0] * r + b[1]) * r + b[2]) * r + b[3]) * r + b[4]) * r + 1)
    );
  }
  const q = Math.sqrt(-2 * Math.log(1 - p));
  return -(
    (((((c[0] * q + c[1]) * q + c[2]) * q + c[3]) * q + c[4]) * q + c[5]) /
    ((((d[0] * q + d[1]) * q + d[2]) * q + d[3]) * q + 1)
  );
}

function niceNum(range, round) {
  if (!isFiniteNum(range) || range <= 0) return 1;
  const exp = Math.floor(Math.log10(range));
  const frac = range / Math.pow(10, exp);
  let nice;
  if (round) {
    if (frac < 1.5) nice = 1;
    else if (frac < 3) nice = 2;
    else if (frac < 7) nice = 5;
    else nice = 10;
  } else {
    if (frac <= 1) nice = 1;
    else if (frac <= 2) nice = 2;
    else if (frac <= 5) nice = 5;
    else nice = 10;
  }
  return nice * Math.pow(10, exp);
}

/**
 * Paul Heckbert nice-numbers axis scale generator.
 * Always returns finite min < max, step > 0, and nicely rounded ticks.
 */
export function niceScale(rawMin, rawMax, maxTicks = 6, { pad = 0.05, tight = false } = {}) {
  let lo = isFiniteNum(rawMin) ? rawMin : 0;
  let hi = isFiniteNum(rawMax) ? rawMax : 1;
  if (lo > hi) [lo, hi] = [hi, lo];
  if (Math.abs(hi - lo) < 1e-12) {
    const delta = Math.abs(lo) > 1e-6 ? Math.abs(lo) * 0.15 : 1;
    lo -= delta;
    hi += delta;
  } else if (!tight && pad > 0) {
    const span = hi - lo;
    lo -= span * pad;
    hi += span * pad;
  }

  const range = niceNum(hi - lo, false);
  const step = niceNum(range / Math.max(2, maxTicks - 1), true);
  const niceMin = tight ? lo : Math.floor(lo / step) * step;
  const niceMax = tight ? hi : Math.ceil(hi / step) * step;

  const ticks = [];
  const start = Math.ceil((niceMin - step * 1e-9) / step) * step;
  const maxIter = 64;
  for (let i = 0; i < maxIter; i++) {
    const v = start + i * step;
    if (v > niceMax + step * 1e-7) break;
    if (v >= niceMin - step * 1e-7) {
      ticks.push(Math.abs(v) < step * 1e-10 ? 0 : Number(v.toPrecision(12)));
    }
  }
  if (ticks.length < 2) {
    ticks.length = 0;
    ticks.push(niceMin, niceMax);
  }
  return { min: niceMin, max: niceMax, step, ticks };
}

function quantileSorted(sorted, q) {
  const n = sorted.length;
  if (n === 0) return NaN;
  if (n === 1) return sorted[0];
  const pos = clamp(q, 0, 1) * (n - 1);
  const lo = Math.floor(pos);
  const hi = Math.ceil(pos);
  if (lo === hi) return sorted[lo];
  return sorted[lo] + (pos - lo) * (sorted[hi] - sorted[lo]);
}

function findBracketIndex(arr, val) {
  const n = arr.length;
  if (n < 2) return 0;
  const asc = arr[n - 1] >= arr[0];
  if (asc) {
    if (val <= arr[0]) return 0;
    if (val >= arr[n - 1]) return n - 2;
    let lo = 0;
    let hi = n - 2;
    while (lo <= hi) {
      const mid = (lo + hi) >> 1;
      if (val >= arr[mid] && val <= arr[mid + 1]) return mid;
      if (val < arr[mid]) hi = mid - 1;
      else lo = mid + 1;
    }
    return clamp(lo, 0, n - 2);
  }
  // Descending monotonic fallback
  if (val >= arr[0]) return 0;
  if (val <= arr[n - 1]) return n - 2;
  for (let i = 0; i < n - 1; i++) {
    if (val <= arr[i] && val >= arr[i + 1]) return i;
  }
  return n - 2;
}

/**
 * Exact bilinear interpolation over row-major grid[iy][ix] at (x, y).
 */
export function bilinearInterpolate(xValues, yValues, grid, x, y) {
  if (!xValues?.length || !yValues?.length || !grid?.length) return NaN;
  const nx = xValues.length;
  const ny = yValues.length;
  if (nx === 1 && ny === 1) return grid[0]?.[0] ?? NaN;

  const ix = findBracketIndex(xValues, x);
  const iy = findBracketIndex(yValues, y);
  const ix1 = Math.min(ix + 1, nx - 1);
  const iy1 = Math.min(iy + 1, ny - 1);

  const x0 = xValues[ix];
  const x1 = xValues[ix1];
  const y0 = yValues[iy];
  const y1 = yValues[iy1];

  const tx = Math.abs(x1 - x0) > 1e-15 ? clamp((x - x0) / (x1 - x0), 0, 1) : 0;
  const ty = Math.abs(y1 - y0) > 1e-15 ? clamp((y - y0) / (y1 - y0), 0, 1) : 0;

  const z00 = grid[iy]?.[ix];
  const z10 = grid[iy]?.[ix1];
  const z01 = grid[iy1]?.[ix];
  const z11 = grid[iy1]?.[ix1];

  if (!isFiniteNum(z00) || !isFiniteNum(z10) || !isFiniteNum(z01) || !isFiniteNum(z11)) {
    const valid = [z00, z10, z01, z11].filter(isFiniteNum);
    return valid.length ? valid.reduce((a, b) => a + b, 0) / valid.length : NaN;
  }

  return (
    (1 - tx) * (1 - ty) * z00 +
    tx * (1 - ty) * z10 +
    (1 - tx) * ty * z01 +
    tx * ty * z11
  );
}

/**
 * True Marching Squares isoline extractor with saddle-point disambiguation
 * and segment-to-polyline stitching.
 *
 * Grid convention: row-major grid[iy][ix] matching xValues[ix], yValues[iy].
 * Returns Array of polylines, where each polyline is Array<[x, y]>.
 */
export function marchingSquares(xValues, yValues, grid, level) {
  const nx = xValues?.length ?? 0;
  const ny = yValues?.length ?? 0;
  if (nx < 2 || ny < 2 || !grid || !isFiniteNum(level)) return [];

  // Raw segments [[x1, y1], [x2, y2]]
  const segments = [];

  const interp = (a, b, va, vb) => {
    const denom = vb - va;
    if (Math.abs(denom) < 1e-15) return 0.5 * (a + b);
    const t = clamp((level - va) / denom, 0, 1);
    return a + t * (b - a);
  };

  for (let iy = 0; iy < ny - 1; iy++) {
    const row0 = grid[iy];
    const row1 = grid[iy + 1];
    if (!row0 || !row1) continue;
    const y0 = yValues[iy];
    const y1 = yValues[iy + 1];

    for (let ix = 0; ix < nx - 1; ix++) {
      const v00 = row0[ix];
      const v10 = row0[ix + 1];
      const v11 = row1[ix + 1];
      const v01 = row1[ix];
      if (!isFiniteNum(v00) || !isFiniteNum(v10) || !isFiniteNum(v11) || !isFiniteNum(v01)) {
        continue;
      }

      const b0 = v00 >= level ? 1 : 0;
      const b1 = v10 >= level ? 2 : 0;
      const b2 = v11 >= level ? 4 : 0;
      const b3 = v01 >= level ? 8 : 0;
      const mask = b0 | b1 | b2 | b3;
      if (mask === 0 || mask === 15) continue;

      const x0 = xValues[ix];
      const x1 = xValues[ix + 1];

      // Edge 0: bottom (v00 - v10), Edge 1: right (v10 - v11),
      // Edge 2: top (v01 - v11),    Edge 3: left (v00 - v01)
      const edgePt = (e) => {
        switch (e) {
          case 0:
            return [interp(x0, x1, v00, v10), y0];
          case 1:
            return [x1, interp(y0, y1, v10, v11)];
          case 2:
            return [interp(x0, x1, v01, v11), y1];
          case 3:
            return [x0, interp(y0, y1, v00, v01)];
          default:
            return [x0, y0];
        }
      };

      let pairs;
      switch (mask) {
        case 1:
        case 14:
          pairs = [[3, 0]];
          break;
        case 2:
        case 13:
          pairs = [[0, 1]];
          break;
        case 3:
        case 12:
          pairs = [[3, 1]];
          break;
        case 4:
        case 11:
          pairs = [[1, 2]];
          break;
        case 6:
        case 9:
          pairs = [[0, 2]];
          break;
        case 7:
        case 8:
          pairs = [[3, 2]];
          break;
        case 5: {
          // Saddle: corners 0 (bottom-left) & 2 (top-right) >= level
          const vCenter = 0.25 * (v00 + v10 + v11 + v01);
          pairs = vCenter >= level ? [[3, 2], [0, 1]] : [[3, 0], [1, 2]];
          break;
        }
        case 10: {
          // Saddle: corners 1 (bottom-right) & 3 (top-left) >= level
          const vCenter = 0.25 * (v00 + v10 + v11 + v01);
          pairs = vCenter >= level ? [[3, 0], [1, 2]] : [[3, 2], [0, 1]];
          break;
        }
        default:
          pairs = [];
      }

      for (const [eA, eB] of pairs) {
        const pA = edgePt(eA);
        const pB = edgePt(eB);
        if (Math.hypot(pA[0] - pB[0], pA[1] - pB[1]) > 1e-12) {
          segments.push([pA, pB]);
        }
      }
    }
  }

  if (segments.length === 0) return [];

  // Stitch segments into continuous polylines by quantized endpoint coordinates
  const xSpan = Math.max(1e-9, Math.abs(xValues[nx - 1] - xValues[0]));
  const ySpan = Math.max(1e-9, Math.abs(yValues[ny - 1] - yValues[0]));
  const keyOf = (pt) =>
    `${Math.round(((pt[0] - xValues[0]) / xSpan) * 1e6)},${Math.round(((pt[1] - yValues[0]) / ySpan) * 1e6)}`;

  const adj = new Map();
  const addAdj = (k, segIdx) => {
    let list = adj.get(k);
    if (!list) {
      list = [];
      adj.set(k, list);
    }
    list.push(segIdx);
  };

  for (let i = 0; i < segments.length; i++) {
    addAdj(keyOf(segments[i][0]), i);
    addAdj(keyOf(segments[i][1]), i);
  }

  const used = new Uint8Array(segments.length);
  const polylines = [];

  for (let i = 0; i < segments.length; i++) {
    if (used[i]) continue;
    used[i] = 1;
    const chain = [segments[i][0], segments[i][1]];

    // Extend forward from tail
    let guard = 0;
    while (guard++ < segments.length + 2) {
      const tailKey = keyOf(chain[chain.length - 1]);
      const candidates = adj.get(tailKey);
      let nextIdx = -1;
      if (candidates) {
        for (const c of candidates) {
          if (!used[c]) {
            nextIdx = c;
            break;
          }
        }
      }
      if (nextIdx === -1) break;
      used[nextIdx] = 1;
      const seg = segments[nextIdx];
      if (keyOf(seg[0]) === tailKey) chain.push(seg[1]);
      else chain.push(seg[0]);
    }

    // Extend backward from head
    guard = 0;
    while (guard++ < segments.length + 2) {
      const headKey = keyOf(chain[0]);
      const candidates = adj.get(headKey);
      let prevIdx = -1;
      if (candidates) {
        for (const c of candidates) {
          if (!used[c]) {
            prevIdx = c;
            break;
          }
        }
      }
      if (prevIdx === -1) break;
      used[prevIdx] = 1;
      const seg = segments[prevIdx];
      if (keyOf(seg[1]) === headKey) chain.unshift(seg[0]);
      else chain.unshift(seg[1]);
    }

    polylines.push(chain);
  }

  return polylines;
}

/**
 * Given a polyline in pixel coordinates [[px, py], ...], find a clean interior point
 * (near a given arc-length fraction) and upright text rotation angle in degrees (-85..+85).
 */
function samplePolylineLabelPose(pxPts, frac = 0.5) {
  if (pxPts.length < 2) return null;
  const cum = [0];
  for (let i = 1; i < pxPts.length; i++) {
    cum.push(cum[i - 1] + Math.hypot(pxPts[i][0] - pxPts[i - 1][0], pxPts[i][1] - pxPts[i - 1][1]));
  }
  const totalLen = cum[cum.length - 1];
  if (totalLen < 28) return null;

  const target = totalLen * clamp(frac, 0.15, 0.85);
  let idx = 0;
  while (idx < cum.length - 2 && cum[idx + 1] < target) idx++;
  const segLen = Math.max(1e-6, cum[idx + 1] - cum[idx]);
  const t = clamp((target - cum[idx]) / segLen, 0, 1);
  const x = pxPts[idx][0] + t * (pxPts[idx + 1][0] - pxPts[idx][0]);
  const y = pxPts[idx][1] + t * (pxPts[idx + 1][1] - pxPts[idx][1]);

  // Smooth tangent over +/- 2 vertices to avoid kinks
  const iA = Math.max(0, idx - 1);
  const iB = Math.min(pxPts.length - 1, idx + 2);
  const dx = pxPts[iB][0] - pxPts[iA][0];
  const dy = pxPts[iB][1] - pxPts[iA][1];
  let deg = (Math.atan2(dy, dx) * 180) / Math.PI;
  if (deg > 90) deg -= 180;
  if (deg < -90) deg += 180;

  return { x, y, angle: deg, totalLen };
}

// ============================================================================
// 3. Scientific Colormaps & Series Palettes
// ============================================================================

export const COLORMAPS = {
  'design-expert': [
    [0.0, [29, 78, 216]],    // Royal Blue
    [0.18, [14, 165, 233]],  // Azure Cyan
    [0.36, [16, 185, 129]],  // Emerald Green
    [0.54, [132, 204, 22]],  // Lime Green
    [0.70, [250, 204, 21]],  // Bright Yellow
    [0.85, [249, 115, 22]],  // Warm Orange
    [1.0, [220, 38, 38]],    // Crimson Red
  ],
  viridis: [
    [0.0, [68, 1, 84]],
    [0.25, [59, 82, 139]],
    [0.5, [33, 145, 140]],
    [0.75, [94, 201, 98]],
    [1.0, [253, 231, 37]],
  ],
  plasma: [
    [0.0, [13, 8, 135]],
    [0.25, [126, 3, 168]],
    [0.5, [204, 71, 120]],
    [0.75, [248, 149, 64]],
    [1.0, [240, 249, 33]],
  ],
  thermal: [
    [0.0, [15, 23, 42]],
    [0.22, [30, 64, 175]],
    [0.44, [2, 132, 199]],
    [0.64, [16, 185, 129]],
    [0.82, [245, 158, 11]],
    [1.0, [220, 38, 38]],
  ],
  correlation: [
    [0.0, [30, 58, 138]],    // 0.0 Dark Blue (Orthogonal)
    [0.25, [14, 116, 144]],  // 0.25 Deep Cyan
    [0.48, [20, 184, 166]],  // 0.50 Teal
    [0.62, [245, 158, 11]],  // 0.62 Amber
    [0.80, [234, 88, 12]],   // 0.80 Deep Orange
    [1.0, [220, 38, 38]],    // 1.00 Crimson (Aliased/Collinear)
  ],
};

export function getColormapRgb(t, name = 'design-expert') {
  const stops = COLORMAPS[name] ?? COLORMAPS['design-expert'];
  const u = clamp(isFiniteNum(t) ? t : 0, 0, 1);
  if (u <= stops[0][0]) return stops[0][1];
  const last = stops[stops.length - 1];
  if (u >= last[0]) return last[1];
  for (let i = 0; i < stops.length - 1; i++) {
    const [t0, c0] = stops[i];
    const [t1, c1] = stops[i + 1];
    if (u >= t0 && u <= t1) {
      const f = (u - t0) / Math.max(1e-9, t1 - t0);
      return [
        Math.round(c0[0] + f * (c1[0] - c0[0])),
        Math.round(c0[1] + f * (c1[1] - c0[1])),
        Math.round(c0[2] + f * (c1[2] - c0[2])),
      ];
    }
  }
  return last[1];
}

export function getColormapColor(t, name = 'design-expert') {
  const [r, g, b] = getColormapRgb(t, name);
  return `rgb(${r},${g},${b})`;
}

function contrastTextColor(r, g, b) {
  const lum = (0.299 * r + 0.587 * g + 0.114 * b) / 255;
  return lum > 0.56 ? '#0f172a' : '#ffffff';
}

const SERIES_PALETTE = [
  '#0284c7', // Sapphire
  '#dc2626', // Crimson
  '#059669', // Emerald
  '#d97706', // Amber
  '#7c3aed', // Violet
  '#0891b2', // Cyan
  '#db2777', // Rose
  '#4f46e5', // Indigo
  '#65a30d', // Olive
  '#ea580c', // Orange
];

const SERIES_DASHES = ['', '6,3', '2,2.5', '9,3,2,3', '10,4'];

// ============================================================================
// 4. Themes, SVG Helpers, Embedded Publication CSS & Floating Tooltip
// ============================================================================

const THEMES = {
  light: {
    name: 'light',
    bg: '#ffffff',
    plotBg: '#fbfdff',
    ink: '#0f172a',
    inkSecondary: '#334155',
    inkMuted: '#64748b',
    axis: '#334155',
    grid: '#e2e8f0',
    gridMinor: '#f1f5f9',
    border: '#cbd5e1',
    halo: '#ffffff',
    legendBg: 'rgba(255,255,255,0.94)',
    badgeBg: '#f8fafc',
    accent: '#0284c7',
    accentSoft: 'rgba(2,132,199,0.16)',
    emerald: '#059669',
    emeraldSoft: 'rgba(5,150,105,0.14)',
    positive: '#f97316',
    negative: '#2563eb',
    danger: '#dc2626',
    warning: '#d97706',
    mutedPoint: '#64748b',
  },
  dark: {
    name: 'dark',
    bg: 'transparent',
    plotBg: 'rgba(15,23,42,0.38)',
    ink: '#f1f5f9',
    inkSecondary: '#cbd5e1',
    inkMuted: '#94a3b8',
    axis: '#94a3b8',
    grid: 'rgba(148,163,184,0.18)',
    gridMinor: 'rgba(148,163,184,0.09)',
    border: 'rgba(148,163,184,0.32)',
    halo: '#0f172a',
    legendBg: 'rgba(15,23,42,0.88)',
    badgeBg: 'rgba(30,41,59,0.90)',
    accent: '#38bdf8',
    accentSoft: 'rgba(56,189,248,0.18)',
    emerald: '#34d399',
    emeraldSoft: 'rgba(52,211,153,0.16)',
    positive: '#fb923c',
    negative: '#60a5fa',
    danger: '#f87171',
    warning: '#fbbf24',
    mutedPoint: '#94a3b8',
  },
};

function resolveTheme(options = {}) {
  const requested =
    options?.theme ??
    (typeof document !== 'undefined'
      ? document.documentElement?.getAttribute('data-theme') || 'light'
      : 'light');
  return requested === 'dark' ? THEMES.dark : THEMES.light;
}

function buildSvgStyleCss(theme) {
  return `
    .svg2d-root { font-family: ${FONT_STACK}; }
    .svg2d-bg { fill: ${theme.bg}; }
    .svg2d-plot-bg { fill: ${theme.plotBg}; stroke: ${theme.border}; stroke-width: 1; }
    .svg2d-title { fill: ${theme.ink}; font-size: 14px; font-weight: 700; letter-spacing: -0.01em; }
    .svg2d-subtitle { fill: ${theme.inkMuted}; font-size: 11px; font-weight: 500; }
    .svg2d-axis-label { fill: ${theme.inkSecondary}; font-size: 11.5px; font-weight: 600; }
    .svg2d-tick-label { fill: ${theme.inkMuted}; font-size: 10.5px; font-variant-numeric: tabular-nums; }
    .svg2d-axis-line { stroke: ${theme.axis}; stroke-width: 1.25; fill: none; }
    .svg2d-tick-line { stroke: ${theme.axis}; stroke-width: 1; fill: none; }
    .svg2d-grid-line { stroke: ${theme.grid}; stroke-width: 1; fill: none; }
    .svg2d-grid-minor { stroke: ${theme.gridMinor}; stroke-width: 0.8; fill: none; }
    .svg2d-legend-bg { fill: ${theme.legendBg}; stroke: ${theme.border}; stroke-width: 1; }
    .svg2d-legend-text { fill: ${theme.inkSecondary}; font-size: 10.5px; font-weight: 500; }
    .svg2d-badge-bg { fill: ${theme.badgeBg}; stroke: ${theme.border}; stroke-width: 1; }
    .svg2d-badge-label { fill: ${theme.inkMuted}; font-size: 9.5px; font-weight: 600; text-transform: uppercase; letter-spacing: 0.03em; }
    .svg2d-badge-value { fill: ${theme.ink}; font-size: 11px; font-weight: 700; font-variant-numeric: tabular-nums; }
    .svg2d-ink { fill: ${theme.ink}; }
    .svg2d-ink-secondary { fill: ${theme.inkSecondary}; }
    .svg2d-ink-muted { fill: ${theme.inkMuted}; }
    .svg2d-halo { paint-order: stroke; stroke: ${theme.halo}; stroke-width: 3.5px; stroke-linejoin: round; }
    .svg2d-halo-white { paint-order: stroke; stroke: #ffffff; stroke-width: 3.8px; stroke-linejoin: round; }
    .svg2d-interactive { cursor: pointer; transition: opacity 120ms ease; }
    .svg2d-interactive:hover { opacity: 0.88; }
  `.trim();
}

function el(tag, attrs = {}, textContent = null) {
  const node = document.createElementNS(SVG_NS, tag);
  for (const [k, v] of Object.entries(attrs)) {
    if (v === undefined || v === null) continue;
    if (k === 'xlink:href') node.setAttributeNS(XLINK_NS, k, String(v));
    else node.setAttribute(k, String(v));
  }
  if (textContent !== null && textContent !== undefined) {
    node.textContent = String(textContent);
  }
  return node;
}

function createSvgRoot(container, width, height, options = {}) {
  const theme = resolveTheme(options);
  if (container && !options.append) {
    container.innerHTML = '';
  }

  const svg = el('svg', {
    class: 'svg2d-root',
    viewBox: `0 0 ${width} ${height}`,
    width: '100%',
    preserveAspectRatio: 'xMidYMid meet',
    role: 'img',
    'aria-label': options.ariaLabel || options.title || 'LuminaDOE Scientific Chart',
    'data-svg2d-width': width,
    'data-svg2d-height': height,
    'data-svg2d-theme': theme.name,
  });
  svg.style.display = 'block';
  svg.style.width = '100%';
  svg.style.height = 'auto';
  svg.style.maxWidth = '100%';
  svg.style.userSelect = 'none';

  const defs = el('defs');
  svg.appendChild(defs);

  const styleEl = el('style', { 'data-svg2d-style': 'true' }, buildSvgStyleCss(theme));
  svg.appendChild(styleEl);

  const bgRect = el('rect', {
    class: 'svg2d-bg',
    x: 0,
    y: 0,
    width,
    height,
    rx: options.radius ?? 8,
    'data-svg2d-bg': 'true',
  });
  svg.appendChild(bgRect);

  if (container) {
    container.appendChild(svg);
  }

  if (options.toolbar) {
    const tb = typeof options.toolbar === 'string' ? { baseName: options.toolbar } : options.toolbar;
    attachChartToolbar(container, svg, tb.baseName || 'luminadoe-chart', tb.extraControls);
  }

  return { svg, defs, theme, width, height };
}

function addClipRect(defs, x, y, w, h) {
  const id = uid('svg2d-clip');
  const cp = el('clipPath', { id });
  cp.appendChild(el('rect', { x, y, width: Math.max(0, w), height: Math.max(0, h) }));
  defs.appendChild(cp);
  return id;
}

function drawEmptyState(container, message, options = {}) {
  const w = options.width ?? 640;
  const h = options.height ?? 360;
  const { svg, theme } = createSvgRoot(container, w, h, options);
  if (options.title) {
    svg.appendChild(el('text', { class: 'svg2d-title', x: 24, y: 30 }, options.title));
  }
  svg.appendChild(
    el('rect', {
      class: 'svg2d-plot-bg',
      x: 32,
      y: 52,
      width: w - 64,
      height: h - 84,
      rx: 8,
    })
  );
  svg.appendChild(
    el(
      'text',
      {
        class: 'svg2d-ink-muted',
        x: w / 2,
        y: h / 2 + 6,
        'text-anchor': 'middle',
        'font-size': 13,
        'font-weight': 500,
        'data-pub-fill': '#475569',
      },
      message || 'No data available for this plot'
    )
  );
  void theme;
  return svg;
}

// ---------- Floating Tooltip & Scoped UI Styles ----------

let _tooltipEl = null;

function ensureUiStyles() {
  if (typeof document === 'undefined') return;
  if (document.getElementById('svg2d-ui-styles')) return;
  const st = document.createElement('style');
  st.id = 'svg2d-ui-styles';
  st.textContent = `
    .svg2d-tooltip {
      position: fixed;
      z-index: 99999;
      pointer-events: none;
      opacity: 0;
      transition: opacity 110ms ease;
      max-width: 290px;
      padding: 8px 11px;
      border-radius: 9px;
      font-family: ${FONT_STACK};
      font-size: 11.5px;
      line-height: 1.45;
      font-variant-numeric: tabular-nums;
      background: rgba(255, 255, 255, 0.96);
      color: #0f172a;
      border: 1px solid rgba(15, 23, 42, 0.14);
      box-shadow: 0 10px 28px rgba(15, 23, 42, 0.16), 0 1px 3px rgba(15, 23, 42, 0.08);
      backdrop-filter: blur(10px);
    }
    [data-theme="dark"] .svg2d-tooltip,
    .svg2d-tooltip.svg2d-tooltip-dark {
      background: rgba(15, 23, 42, 0.95);
      color: #f1f5f9;
      border: 1px solid rgba(148, 163, 184, 0.30);
      box-shadow: 0 12px 32px rgba(2, 6, 23, 0.55);
    }
    .svg2d-tooltip-title {
      font-weight: 700;
      margin-bottom: 3px;
      font-size: 12px;
      border-bottom: 1px solid rgba(148, 163, 184, 0.25);
      padding-bottom: 3px;
    }
    .svg2d-tooltip-row {
      display: flex;
      justify-content: space-between;
      gap: 14px;
    }
    .svg2d-tooltip-k { opacity: 0.72; }
    .svg2d-tooltip-v { font-weight: 600; text-align: right; }
    .svg2d-toolbar {
      display: flex;
      align-items: center;
      justify-content: flex-end;
      flex-wrap: wrap;
      gap: 5px;
      padding: 4px 6px;
      margin-bottom: 4px;
      font-family: ${FONT_STACK};
    }
    .svg2d-tb-btn {
      appearance: none;
      border: 1px solid rgba(100, 116, 139, 0.32);
      background: rgba(255, 255, 255, 0.82);
      color: #1e293b;
      font-size: 11px;
      font-weight: 600;
      padding: 3px 8px;
      border-radius: 6px;
      cursor: pointer;
      line-height: 1.3;
      transition: background 120ms ease, border-color 120ms ease, transform 90ms ease;
    }
    .svg2d-tb-btn:hover {
      background: #ffffff;
      border-color: #0284c7;
      color: #0284c7;
    }
    .svg2d-tb-btn:active { transform: translateY(0.5px); }
    [data-theme="dark"] .svg2d-tb-btn {
      background: rgba(30, 41, 59, 0.80);
      color: #e2e8f0;
      border-color: rgba(148, 163, 184, 0.30);
    }
    [data-theme="dark"] .svg2d-tb-btn:hover {
      background: rgba(51, 65, 85, 0.95);
      border-color: #38bdf8;
      color: #38bdf8;
    }
  `;
  document.head?.appendChild(st);
}

function getTooltipEl(themeName) {
  if (typeof document === 'undefined') return null;
  ensureUiStyles();
  if (!_tooltipEl || !document.body?.contains(_tooltipEl)) {
    _tooltipEl = document.createElement('div');
    _tooltipEl.id = 'svg2d-tooltip';
    _tooltipEl.className = 'svg2d-tooltip';
    document.body?.appendChild(_tooltipEl);
  }
  _tooltipEl.classList.toggle('svg2d-tooltip-dark', themeName === 'dark');
  return _tooltipEl;
}

function showTooltip(evt, html, themeName = 'light') {
  const tip = getTooltipEl(themeName);
  if (!tip) return;
  tip.innerHTML = html;
  tip.style.opacity = '1';
  positionTooltip(evt, tip);
}

function positionTooltip(evt, tip = _tooltipEl) {
  if (!tip || !evt) return;
  const pad = 14;
  const vw = window.innerWidth || 1280;
  const vh = window.innerHeight || 800;
  const rect = tip.getBoundingClientRect();
  let left = (evt.clientX ?? 0) + pad;
  let top = (evt.clientY ?? 0) + pad;
  if (left + rect.width + 8 > vw) left = Math.max(8, (evt.clientX ?? 0) - rect.width - pad);
  if (top + rect.height + 8 > vh) top = Math.max(8, (evt.clientY ?? 0) - rect.height - pad);
  tip.style.left = `${Math.round(left)}px`;
  tip.style.top = `${Math.round(top)}px`;
}

function hideTooltip() {
  if (_tooltipEl) _tooltipEl.style.opacity = '0';
}

function tooltipHtml(title, rows) {
  const head = title ? `<div class="svg2d-tooltip-title">${escapeHtml(title)}</div>` : '';
  const body = (rows || [])
    .filter((r) => r && r[1] !== undefined && r[1] !== null && r[1] !== '')
    .map(
      ([k, v]) =>
        `<div class="svg2d-tooltip-row"><span class="svg2d-tooltip-k">${escapeHtml(k)}</span><span class="svg2d-tooltip-v">${escapeHtml(v)}</span></div>`
    )
    .join('');
  return head + body;
}

function bindTooltip(node, contentOrFn, themeName = 'light') {
  if (!node || typeof node.addEventListener !== 'function') return;
  node.addEventListener('pointerenter', (evt) => {
    const html = typeof contentOrFn === 'function' ? contentOrFn(evt) : contentOrFn;
    if (html) showTooltip(evt, html, themeName);
  });
  node.addEventListener('pointermove', (evt) => {
    if (_tooltipEl && _tooltipEl.style.opacity === '1') positionTooltip(evt);
  });
  node.addEventListener('pointerleave', () => hideTooltip());
}

// ============================================================================
// 5. Publication-Grade Export Utilities (Vector SVG & High-DPI 300/600 PNG)
// ============================================================================

function ensureExt(filename, ext) {
  const base = (filename || 'luminadoe-chart').trim();
  return base.toLowerCase().endsWith(ext) ? base : `${base}${ext}`;
}

function triggerDownloadUrl(url, filename) {
  if (typeof document === 'undefined') return;
  const a = document.createElement('a');
  a.href = url;
  a.download = filename;
  a.style.display = 'none';
  document.body?.appendChild(a);
  a.click();
  setTimeout(() => {
    a.remove();
  }, 100);
}

/**
 * Clone an SVG chart and transform it into a crisp, self-contained, solid-white
 * publication-ready SVG string (zero dark-mode transparency, publication slate ink).
 */
export function preparePublicationSvg(svgEl) {
  if (!svgEl) throw new Error('preparePublicationSvg requires a valid SVG element');
  const clone = svgEl.cloneNode(true);

  const vbAttr = clone.getAttribute('viewBox');
  let vbX = 0;
  let vbY = 0;
  let width = Number(clone.getAttribute('data-svg2d-width')) || 720;
  let height = Number(clone.getAttribute('data-svg2d-height')) || 460;
  if (vbAttr) {
    const parts = vbAttr.trim().split(/[\s,]+/).map(Number);
    if (parts.length === 4 && parts.every(isFiniteNum)) {
      [vbX, vbY, width, height] = parts;
    }
  }

  clone.setAttribute('xmlns', SVG_NS);
  clone.setAttribute('xmlns:xlink', XLINK_NS);
  clone.setAttribute('width', String(width));
  clone.setAttribute('height', String(height));
  clone.setAttribute('viewBox', `${vbX} ${vbY} ${width} ${height}`);
  clone.removeAttribute('style');
  clone.removeAttribute('data-svg2d-theme');

  // Remove transient hover / interactive-only nodes
  clone.querySelectorAll('[data-export-ignore="true"]').forEach((n) => n.remove());

  // Swap embedded style block to publication light theme
  const pubCss = buildSvgStyleCss(THEMES.light);
  const styleNode = clone.querySelector('style[data-svg2d-style="true"]');
  if (styleNode) {
    styleNode.textContent = pubCss;
  } else {
    const st = el('style', { 'data-svg2d-style': 'true' }, pubCss);
    clone.insertBefore(st, clone.firstChild);
  }

  // Apply explicit publication overrides on elements with data-pub-* attributes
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

  // Ensure crisp solid white background with square corners
  const existingBg = clone.querySelector('[data-svg2d-bg="true"]');
  if (existingBg) {
    existingBg.setAttribute('fill', '#ffffff');
    existingBg.setAttribute('x', String(vbX));
    existingBg.setAttribute('y', String(vbY));
    existingBg.setAttribute('width', String(width));
    existingBg.setAttribute('height', String(height));
    existingBg.setAttribute('rx', '0');
  } else {
    const bg = el('rect', { x: vbX, y: vbY, width, height, fill: '#ffffff' });
    const styleRef = clone.querySelector('style');
    if (styleRef?.nextSibling) clone.insertBefore(bg, styleRef.nextSibling);
    else clone.insertBefore(bg, clone.firstChild);
  }

  const serializer = new XMLSerializer();
  let raw = serializer.serializeToString(clone);
  if (!raw.startsWith('<?xml')) {
    raw = `<?xml version="1.0" encoding="UTF-8"?>\n${raw}`;
  }
  return { svgString: raw, width, height };
}

/**
 * Export an SVG chart as a clean solid-white publication vector .svg file.
 * Returns the serialized publication SVG string.
 */
export function exportSvgVector(svgEl, filename = 'luminadoe-chart.svg', options = {}) {
  const { svgString } = preparePublicationSvg(svgEl);
  const shouldDownload = options?.download !== false;
  if (shouldDownload && typeof document !== 'undefined') {
    downloadText(ensureExt(filename, '.svg'), svgString, 'image/svg+xml;charset=utf-8').catch(() => {});
  }
  return svgString;
}

/**
 * Export an SVG chart to a crisp high-DPI PNG (default 300 DPI; supports 600 DPI)
 * on a solid #ffffff publication background.
 * Returns a Promise resolving to the PNG DataURL (always; skips download when download === false).
 */
export async function exportSvgToPng(svgEl, filename = 'luminadoe-chart.png', dpi = 300, download = true) {
  let targetDpi = dpi;
  let shouldDownload = download;
  if (typeof dpi === 'object' && dpi !== null) {
    targetDpi = dpi.dpi ?? 300;
    shouldDownload = dpi.download ?? true;
  } else if (typeof download === 'object' && download !== null) {
    shouldDownload = download.download ?? true;
  }

  const { svgString, width, height } = preparePublicationSvg(svgEl);
  const scale = Math.max(1, Number(targetDpi || 300) / 96);
  const outW = Math.max(1, Math.round(width * scale));
  const outH = Math.max(1, Math.round(height * scale));

  const canvas = document.createElement('canvas');
  canvas.width = outW;
  canvas.height = outH;
  const ctx = canvas.getContext('2d');
  if (!ctx) throw new Error('Unable to obtain 2D canvas context for PNG export');

  ctx.fillStyle = '#ffffff';
  ctx.fillRect(0, 0, outW, outH);
  ctx.imageSmoothingEnabled = true;
  ctx.imageSmoothingQuality = 'high';

  const img = await new Promise((resolve, reject) => {
    const image = new Image();
    image.crossOrigin = 'anonymous';
    image.onload = () => resolve(image);
    image.onerror = () => {
      // Fallback to Blob URL if data URI failed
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
          reject(err || new Error('Failed to load SVG into image for PNG export'));
        };
        retryImg.src = blobUrl;
      } else {
        reject(new Error('Failed to load SVG into image for PNG export'));
      }
    };
    image.src = `data:image/svg+xml;charset=utf-8,${encodeURIComponent(svgString)}`;
  });

  ctx.drawImage(img, 0, 0, outW, outH);
  const dataUrl = canvas.toDataURL('image/png');

  if (shouldDownload) {
    await downloadBase64(ensureExt(filename, '.png'), dataUrl, 'image/png');
  }
  return dataUrl;
}

/**
 * Attach a compact header export toolbar (SVG, PNG 300 DPI, PNG 600 DPI + optional extraControls)
 * to a chart container.
 */
export function attachChartToolbar(container, svgEl, baseName = 'luminadoe-chart', extraControls = []) {
  if (!container || !svgEl) return null;
  ensureUiStyles();

  // Remove previous toolbar in this container to prevent duplicates on re-render
  container.querySelectorAll(':scope > .svg2d-toolbar').forEach((n) => n.remove());

  const bar = document.createElement('div');
  bar.className = 'svg2d-toolbar';

  const controls = Array.isArray(extraControls)
    ? extraControls
    : extraControls
      ? [extraControls]
      : [];

  for (const ctrl of controls) {
    if (!ctrl) continue;
    if (typeof Node !== 'undefined' && ctrl instanceof Node) {
      bar.appendChild(ctrl);
    } else if (typeof ctrl === 'object' && ctrl.label) {
      const btn = document.createElement('button');
      btn.type = 'button';
      btn.className = `svg2d-tb-btn ${ctrl.className || ''}`.trim();
      btn.textContent = ctrl.label;
      if (ctrl.title) btn.title = ctrl.title;
      if (ctrl.active) btn.setAttribute('data-active', 'true');
      if (typeof ctrl.onClick === 'function') btn.addEventListener('click', ctrl.onClick);
      bar.appendChild(btn);
    }
  }

  const mkBtn = (label, title, handler) => {
    const b = document.createElement('button');
    b.type = 'button';
    b.className = 'svg2d-tb-btn';
    b.textContent = label;
    b.title = title;
    b.addEventListener('click', handler);
    return b;
  };

  const safeBase = String(baseName || 'luminadoe-chart').replace(/[^a-zA-Z0-9._-]+/g, '_');

  bar.appendChild(
    mkBtn('SVG', 'Export publication vector SVG (solid white background)', () => {
      exportSvgVector(svgEl, `${safeBase}.svg`);
    })
  );
  bar.appendChild(
    mkBtn('PNG 300 DPI', 'Export 300 DPI journal-quality PNG', () => {
      exportSvgToPng(svgEl, `${safeBase}_300dpi.png`, 300);
    })
  );
  bar.appendChild(
    mkBtn('PNG 600 DPI', 'Export 600 DPI ultra-high-resolution PNG', () => {
      exportSvgToPng(svgEl, `${safeBase}_600dpi.png`, 600);
    })
  );

  // Insert toolbar right before the SVG element so it sits cleanly in the header
  if (svgEl.parentNode === container) {
    container.insertBefore(bar, svgEl);
  } else {
    container.prepend(bar);
  }
  return bar;
}

// ============================================================================
// 6. Shared Cartesian Frame, Legends & Colorbar Helpers
// ============================================================================

function computeLeftMargin(yTickLabels, minMargin = 62) {
  const maxW = (yTickLabels || []).reduce((m, s) => Math.max(m, estimateTextWidth(s, 10.5)), 24);
  return Math.round(Math.max(minMargin, maxW + 34));
}

function drawTitleHeader(svg, width, title, subtitle) {
  let yCursor = 24;
  if (title) {
    svg.appendChild(el('text', { class: 'svg2d-title', x: 18, y: yCursor }, title));
    yCursor += 16;
  }
  if (subtitle) {
    svg.appendChild(el('text', { class: 'svg2d-subtitle', x: 18, y: yCursor }, subtitle));
    yCursor += 12;
  }
  return yCursor;
}

/**
 * Draw crisp Cartesian plot frame, gridlines, ticks, and non-overlapping axis labels.
 */
function drawCartesianFrame(svg, cfg) {
  const {
    x0,
    y0,
    pw,
    ph,
    xScale,
    yScale,
    xTicks,
    yTicks,
    xTickFormat,
    yTickFormat,
    xLabel,
    yLabel,
    xGrid = true,
    yGrid = true,
    xTickRotate = 0,
  } = cfg;

  // Plot background box
  svg.appendChild(el('rect', { class: 'svg2d-plot-bg', x: x0, y: y0, width: pw, height: ph }));

  const gridG = el('g', { class: 'svg2d-grid-layer' });
  const axisG = el('g', { class: 'svg2d-axis-layer' });

  // Vertical gridlines + X ticks
  if (xTicks?.length) {
    let lastLabelRight = -Infinity;
    for (const tk of xTicks) {
      const val = typeof tk === 'object' ? tk.value : tk;
      const lbl = typeof tk === 'object' ? tk.label : xTickFormat ? xTickFormat(val) : String(val);
      const px = xScale(val);
      if (px < x0 - 1 || px > x0 + pw + 1) continue;

      if (xGrid) {
        gridG.appendChild(
          el('line', { class: 'svg2d-grid-line', x1: px, y1: y0, x2: px, y2: y0 + ph })
        );
      }
      axisG.appendChild(
        el('line', { class: 'svg2d-tick-line', x1: px, y1: y0 + ph, x2: px, y2: y0 + ph + 5 })
      );

      const estW = estimateTextWidth(lbl, 10.5);
      if (xTickRotate) {
        axisG.appendChild(
          el(
            'text',
            {
              class: 'svg2d-tick-label',
              x: px,
              y: y0 + ph + 14,
              'text-anchor': 'end',
              transform: `rotate(${xTickRotate}, ${px}, ${y0 + ph + 14})`,
            },
            lbl
          )
        );
      } else if (px - estW * 0.5 >= lastLabelRight + 6) {
        axisG.appendChild(
          el(
            'text',
            {
              class: 'svg2d-tick-label',
              x: px,
              y: y0 + ph + 18,
              'text-anchor': 'middle',
            },
            lbl
          )
        );
        lastLabelRight = px + estW * 0.5;
      }
    }
  }

  // Horizontal gridlines + Y ticks
  let maxYLabelW = 0;
  if (yTicks?.length) {
    let lastLabelY = Infinity;
    // Draw from bottom to top or check spacing both ways
    const sortedTicks = [...yTicks].sort((a, b) => {
      const va = typeof a === 'object' ? a.value : a;
      const vb = typeof b === 'object' ? b.value : b;
      return yScale(vb) - yScale(va);
    });
    for (const tk of sortedTicks) {
      const val = typeof tk === 'object' ? tk.value : tk;
      const lbl = typeof tk === 'object' ? tk.label : yTickFormat ? yTickFormat(val) : String(val);
      const py = yScale(val);
      if (py < y0 - 1 || py > y0 + ph + 1) continue;

      if (yGrid) {
        gridG.appendChild(
          el('line', {
            class: tk?.emphasized ? 'svg2d-axis-line' : 'svg2d-grid-line',
            x1: x0,
            y1: py,
            x2: x0 + pw,
            y2: py,
            opacity: tk?.emphasized ? 0.35 : 1,
          })
        );
      }
      axisG.appendChild(
        el('line', { class: 'svg2d-tick-line', x1: x0 - 5, y1: py, x2: x0, y2: py })
      );

      if (Math.abs(py - lastLabelY) >= 13) {
        axisG.appendChild(
          el(
            'text',
            {
              class: 'svg2d-tick-label',
              x: x0 - 9,
              y: py + 3.5,
              'text-anchor': 'end',
            },
            lbl
          )
        );
        maxYLabelW = Math.max(maxYLabelW, estimateTextWidth(lbl, 10.5));
        lastLabelY = py;
      }
    }
  }

  // Crisp left & bottom axes spines
  axisG.appendChild(
    el('path', {
      class: 'svg2d-axis-line',
      d: `M ${x0} ${y0} L ${x0} ${y0 + ph} L ${x0 + pw} ${y0 + ph}`,
    })
  );

  // Axis Titles
  if (xLabel) {
    const xLabelY = y0 + ph + (xTickRotate ? 52 : 38);
    axisG.appendChild(
      el(
        'text',
        {
          class: 'svg2d-axis-label',
          x: x0 + pw / 2,
          y: xLabelY,
          'text-anchor': 'middle',
        },
        xLabel
      )
    );
  }
  if (yLabel) {
    const yLabelX = Math.max(15, x0 - maxYLabelW - 22);
    const yLabelY = y0 + ph / 2;
    axisG.appendChild(
      el(
        'text',
        {
          class: 'svg2d-axis-label',
          x: yLabelX,
          y: yLabelY,
          'text-anchor': 'middle',
          transform: `rotate(-90, ${yLabelX}, ${yLabelY})`,
        },
        yLabel
      )
    );
  }

  svg.appendChild(gridG);
  svg.appendChild(axisG);
  return { gridG, axisG };
}

function drawVerticalColorbar(svg, defs, { x, y, width = 16, height, min, max, colormap = 'design-expert', label, ticks }) {
  const gradId = uid('svg2d-cbar');
  const grad = el('linearGradient', { id: gradId, x1: '0%', y1: '100%', x2: '0%', y2: '0%' });
  const stops = COLORMAPS[colormap] ?? COLORMAPS['design-expert'];
  for (const [pos, [r, g, b]] of stops) {
    grad.appendChild(el('stop', { offset: `${(pos * 100).toFixed(1)}%`, 'stop-color': `rgb(${r},${g},${b})` }));
  }
  defs.appendChild(grad);

  const g = el('g', { class: 'svg2d-colorbar' });
  g.appendChild(
    el('rect', {
      x,
      y,
      width,
      height,
      rx: 2,
      fill: `url(#${gradId})`,
      stroke: '#94a3b8',
      'stroke-width': 0.9,
      'data-pub-stroke': '#475569',
    })
  );

  const scaleInfo = ticks ? { ticks, step: (max - min) / Math.max(1, ticks.length - 1) } : niceScale(min, max, 6, { tight: true });
  const span = Math.max(1e-12, max - min);
  for (const tv of scaleInfo.ticks) {
    const frac = clamp((tv - min) / span, 0, 1);
    const py = y + height * (1 - frac);
    g.appendChild(el('line', { class: 'svg2d-tick-line', x1: x + width, y1: py, x2: x + width + 4, y2: py }));
    g.appendChild(
      el(
        'text',
        {
          class: 'svg2d-tick-label',
          x: x + width + 7,
          y: py + 3.5,
          'text-anchor': 'start',
        },
        formatTick(tv, scaleInfo.step)
      )
    );
  }

  if (label) {
    g.appendChild(
      el(
        'text',
        {
          class: 'svg2d-axis-label',
          x: x + width / 2,
          y: y - 9,
          'text-anchor': 'middle',
          'font-size': 10.5,
        },
        label
      )
    );
  }
  svg.appendChild(g);
}

// ============================================================================
// 7. Renderer 1: Normal Probability Plot of Residuals
// ============================================================================

const NORMAL_PROB_TICKS = [1, 5, 10, 20, 30, 50, 70, 80, 90, 95, 99];

export function renderNormalPlot(container, data, options = {}) {
  const rawPts = Array.isArray(data)
    ? data
    : data?.points ?? data?.normal_plot ?? data?.normalPlot ?? [];
  const title = data?.title ?? options.title ?? 'Normal Plot of Residuals';
  const subtitle = data?.subtitle ?? options.subtitle ?? 'Externally Studentized Residuals';
  const xLabel = data?.xLabel ?? options.xLabel ?? 'Externally Studentized Residuals';
  const onPointClick = options.onPointClick ?? data?.onPointClick ?? null;

  // Normalize and sort valid points
  const valid = rawPts
    .map((pt, idx) => {
      const residual = pt.residual ?? pt.x ?? pt.externally_studentized ?? pt.value;
      if (!isFiniteNum(residual)) return null;
      return {
        residual,
        normal_percent: isFiniteNum(pt.normal_percent ?? pt.normalPercent)
          ? (pt.normal_percent ?? pt.normalPercent)
          : null,
        normal_quantile: isFiniteNum(pt.normal_quantile ?? pt.normalQuantile)
          ? (pt.normal_quantile ?? pt.normalQuantile)
          : null,
        run: pt.run_order ?? pt.run ?? idx + 1,
        std: pt.std_order ?? pt.std ?? idx + 1,
        isOutlier: Boolean(pt.is_outlier_t ?? pt.isOutlier),
        raw: pt,
      };
    })
    .filter(Boolean)
    .sort((a, b) => a.residual - b.residual);

  if (valid.length === 0) {
    return drawEmptyState(container, 'No residual data available for Normal Plot', { ...options, title });
  }

  const n = valid.length;
  valid.forEach((p, i) => {
    if (p.normal_percent === null) p.normal_percent = (100 * (i + 0.5)) / n;
    if (p.normal_quantile === null) p.normal_quantile = normInv(clamp(p.normal_percent / 100, 1e-4, 1 - 1e-4));
  });

  const width = options.width ?? 620;
  const height = options.height ?? 410;
  const { svg, defs, theme } = createSvgRoot(container, width, height, { ...options, title });
  const headerBottom = drawTitleHeader(svg, width, title, subtitle);

  const resVals = valid.map((p) => p.residual);
  const xInfo = niceScale(Math.min(...resVals), Math.max(...resVals), 7, { pad: 0.1 });
  const zMin = Math.min(normInv(0.006), ...valid.map((p) => p.normal_quantile - 0.18));
  const zMax = Math.max(normInv(0.994), ...valid.map((p) => p.normal_quantile + 0.18));

  const yTicks = NORMAL_PROB_TICKS.map((pct) => ({
    value: normInv(pct / 100),
    label: String(pct),
    emphasized: pct === 50,
  }));

  const mLeft = computeLeftMargin(yTicks.map((t) => t.label), 58);
  const mRight = 24;
  const mTop = Math.max(headerBottom + 10, 46);
  const mBottom = 50;
  const pw = width - mLeft - mRight;
  const ph = height - mTop - mBottom;

  const xScale = (v) => mLeft + ((v - xInfo.min) / (xInfo.max - xInfo.min)) * pw;
  const yScale = (z) => mTop + ph - ((z - zMin) / (zMax - zMin)) * ph;

  drawCartesianFrame(svg, {
    x0: mLeft,
    y0: mTop,
    pw,
    ph,
    xScale,
    yScale,
    xTicks: xInfo.ticks,
    yTicks,
    xTickFormat: (v) => formatTick(v, xInfo.step),
    xLabel,
    yLabel: 'Normal % Probability',
  });

  const clipId = addClipRect(defs, mLeft, mTop, pw, ph);
  const dataG = el('g', { 'clip-path': `url(#${clipId})` });

  // Design-Expert Q1-Q3 reference line (straight red normal line)
  let slope = 1;
  let intercept = 0;
  if (n >= 4) {
    const q1 = quantileSorted(resVals, 0.25);
    const q3 = quantileSorted(resVals, 0.75);
    const z1 = normInv(0.25);
    const z3 = normInv(0.75);
    if (q3 - q1 > 1e-12) {
      slope = (z3 - z1) / (q3 - q1);
      intercept = z1 - slope * q1;
    } else {
      const meanR = resVals.reduce((a, b) => a + b, 0) / n;
      intercept = -meanR;
    }
  } else if (n >= 2) {
    const meanR = resVals.reduce((a, b) => a + b, 0) / n;
    const meanZ = valid.reduce((a, p) => a + p.normal_quantile, 0) / n;
    const sxx = valid.reduce((a, p) => a + (p.residual - meanR) ** 2, 0);
    const sxz = valid.reduce((a, p) => a + (p.residual - meanR) * (p.normal_quantile - meanZ), 0);
    slope = sxx > 1e-12 ? sxz / sxx : 1;
    intercept = meanZ - slope * meanR;
  }

  const lineZ1 = slope * xInfo.min + intercept;
  const lineZ2 = slope * xInfo.max + intercept;
  dataG.appendChild(
    el('line', {
      x1: xScale(xInfo.min),
      y1: yScale(lineZ1),
      x2: xScale(xInfo.max),
      y2: yScale(lineZ2),
      stroke: theme.danger,
      'stroke-width': 1.85,
      'data-pub-stroke': '#dc2626',
    })
  );

  // Color points subtly from cool blue to warm crimson across residual range (Design-Expert style)
  const rMin = resVals[0];
  const rSpan = Math.max(1e-12, resVals[n - 1] - rMin);

  for (const p of valid) {
    const cx = xScale(p.residual);
    const cy = yScale(p.normal_quantile);
    const fillCol = p.isOutlier
      ? '#dc2626'
      : getColormapColor(0.08 + 0.84 * ((p.residual - rMin) / rSpan), 'design-expert');

    const dot = el('rect', {
      class: 'svg2d-interactive',
      x: cx - 4.2,
      y: cy - 4.2,
      width: 8.4,
      height: 8.4,
      rx: 1.5,
      fill: fillCol,
      stroke: theme.name === 'dark' ? '#0f172a' : '#ffffff',
      'stroke-width': 1.2,
      'data-pub-stroke': '#ffffff',
    });

    bindTooltip(
      dot,
      tooltipHtml(`Run #${p.run} (Std #${p.std})`, [
        ['Residual', formatNum(p.residual, 4)],
        ['Normal %', `${formatNum(p.normal_percent, 2)}%`],
        ['Z-Quantile', formatNum(p.normal_quantile, 3)],
      ]),
      theme.name
    );

    if (typeof onPointClick === 'function') {
      dot.addEventListener('click', () => onPointClick(p.raw));
    }
    dataG.appendChild(dot);
  }

  svg.appendChild(dataG);
  return svg;
}

// ============================================================================
// 8. Renderer 2: Versatile Diagnostic Scatter / Lollipop / Run / Parity Plot
// ============================================================================

export function renderScatterDiagnostic(container, data, options = {}) {
  const rawPts = Array.isArray(data) ? data : data?.points ?? [];
  const title = data?.title ?? options.title ?? 'Diagnostic Plot';
  const subtitle = data?.subtitle ?? options.subtitle ?? '';
  const xLabel = data?.xLabel ?? options.xLabel ?? 'X';
  const yLabel = data?.yLabel ?? options.yLabel ?? 'Y';
  const diagonal = Boolean(data?.diagonal ?? options.diagonal);
  const colorByRun = Boolean(data?.colorByRun ?? options.colorByRun);
  const connected = Boolean(data?.connected ?? options.connected);
  const mode = data?.mode ?? options.mode ?? data?.kind ?? options.kind ?? '';
  const lollipop = Boolean(
    data?.lollipop ??
      data?.stem ??
      options.lollipop ??
      options.stem ??
      ['cooks', 'leverage', 'dffits', 'dfbetas', 'lollipop', 'stem'].includes(String(mode).toLowerCase())
  );
  const onPointClick = options.onPointClick ?? data?.onPointClick ?? null;

  const hLinesRaw = data?.hLines ?? options.hLines ?? [];
  const hLines = hLinesRaw
    .map((h) => {
      if (isFiniteNum(h)) return { value: h, label: '', color: '#dc2626', dashed: true, width: 1.3 };
      if (h && isFiniteNum(h.value ?? h.y)) {
        return {
          value: h.value ?? h.y,
          label: h.label ?? '',
          color: h.color ?? (h.value === 0 ? '#64748b' : '#dc2626'),
          dashed: h.dashed ?? (h.style === 'dashed'),
          width: h.width ?? (h.value === 0 ? 1.1 : 1.5),
          isLimit: h.isLimit ?? (h.value !== 0),
        };
      }
      return null;
    })
    .filter(Boolean);

  const valid = rawPts
    .map((pt, idx) => {
      const x = pt.x ?? pt.run_order ?? pt.run ?? idx + 1;
      const y = pt.y ?? pt.value;
      if (!isFiniteNum(x) || !isFiniteNum(y)) return null;
      return {
        x,
        y,
        run: pt.run_order ?? pt.run ?? idx + 1,
        std: pt.std_order ?? pt.std ?? idx + 1,
        label: pt.label ?? '',
        color: pt.color ?? null,
        isOutlier: Boolean(pt.isOutlier ?? pt.is_outlier ?? pt.highlight),
        extra: pt.extra ?? null,
        raw: pt,
      };
    })
    .filter(Boolean);

  if (valid.length === 0) {
    return drawEmptyState(container, 'No valid points to display', { ...options, title });
  }

  const width = options.width ?? 620;
  const height = options.height ?? 400;
  const { svg, defs, theme } = createSvgRoot(container, width, height, { ...options, title });
  const headerBottom = drawTitleHeader(svg, width, title, subtitle);

  const xs = valid.map((p) => p.x);
  const ys = valid.map((p) => p.y);
  const hVals = hLines.map((h) => h.value);

  let rawXMin = isFiniteNum(data?.xMin ?? options.xMin) ? (data?.xMin ?? options.xMin) : Math.min(...xs);
  let rawXMax = isFiniteNum(data?.xMax ?? options.xMax) ? (data?.xMax ?? options.xMax) : Math.max(...xs);
  let rawYMin = isFiniteNum(data?.yMin ?? options.yMin)
    ? (data?.yMin ?? options.yMin)
    : Math.min(...ys, ...hVals, lollipop ? 0 : Infinity);
  let rawYMax = isFiniteNum(data?.yMax ?? options.yMax)
    ? (data?.yMax ?? options.yMax)
    : Math.max(...ys, ...hVals, lollipop ? 0 : -Infinity);

  if (diagonal && options.syncDiagonalAxes !== false) {
    const sharedMin = Math.min(rawXMin, rawYMin);
    const sharedMax = Math.max(rawXMax, rawYMax);
    rawXMin = sharedMin;
    rawYMin = sharedMin;
    rawXMax = sharedMax;
    rawYMax = sharedMax;
  }

  const xInfo = niceScale(rawXMin, rawXMax, 7, { pad: 0.08 });
  const yInfo = niceScale(rawYMin, rawYMax, 7, { pad: 0.1 });

  const yTickLabels = yInfo.ticks.map((v) => formatTick(v, yInfo.step));
  const mLeft = computeLeftMargin(yTickLabels, 62);
  const hasHLineLabels = hLines.some((h) => h.label);
  const mRight = hasHLineLabels ? 74 : 24;
  const mTop = Math.max(headerBottom + 10, 44);
  const mBottom = 50;
  const pw = width - mLeft - mRight;
  const ph = height - mTop - mBottom;

  const xScale = (v) => mLeft + ((v - xInfo.min) / (xInfo.max - xInfo.min)) * pw;
  const yScale = (v) => mTop + ph - ((v - yInfo.min) / (yInfo.max - yInfo.min)) * ph;

  drawCartesianFrame(svg, {
    x0: mLeft,
    y0: mTop,
    pw,
    ph,
    xScale,
    yScale,
    xTicks: xInfo.ticks,
    yTicks: yInfo.ticks,
    xTickFormat: (v) => formatTick(v, xInfo.step),
    yTickFormat: (v) => formatTick(v, yInfo.step),
    xLabel,
    yLabel,
  });

  const clipId = addClipRect(defs, mLeft, mTop, pw, ph);
  const dataG = el('g', { 'clip-path': `url(#${clipId})` });

  // 45° Identity line for Predicted vs Actual
  if (diagonal) {
    const dMin = Math.max(xInfo.min, yInfo.min);
    const dMax = Math.min(xInfo.max, yInfo.max);
    if (dMax > dMin) {
      dataG.appendChild(
        el('line', {
          x1: xScale(dMin),
          y1: yScale(dMin),
          x2: xScale(dMax),
          y2: yScale(dMax),
          stroke: theme.danger,
          'stroke-width': 1.65,
          'stroke-dasharray': '5,3',
          'data-pub-stroke': '#dc2626',
        })
      );
    }
  }

  // Horizontal reference & threshold lines
  const placedLabelYs = [];
  const labelLayer = el('g', { class: 'svg2d-hline-labels' });
  for (const h of hLines) {
    const py = yScale(h.value);
    if (py < mTop - 2 || py > mTop + ph + 2) continue;
    const isZero = Math.abs(h.value) < 1e-12;
    const strokeCol = h.color || (isZero ? theme.inkMuted : theme.danger);
    const pubStroke = h.color || (isZero ? '#64748b' : '#dc2626');
    dataG.appendChild(
      el('line', {
        x1: mLeft,
        y1: py,
        x2: mLeft + pw,
        y2: py,
        stroke: strokeCol,
        'stroke-width': h.width ?? (isZero ? 1.15 : 1.5),
        'stroke-dasharray': h.dashed ? '6,3.5' : null,
        opacity: isZero ? 0.65 : 0.92,
        'data-pub-stroke': pubStroke,
      })
    );

    if (h.label) {
      let ly = clamp(py + 3.5, mTop + 10, mTop + ph - 4);
      for (const prevY of placedLabelYs) {
        if (Math.abs(ly - prevY) < 12) {
          ly = ly >= prevY ? prevY + 12 : prevY - 12;
        }
      }
      placedLabelYs.push(ly);
      labelLayer.appendChild(
        el(
          'text',
          {
            x: mLeft + pw + 6,
            y: ly,
            fill: strokeCol,
            'font-size': 9.5,
            'font-weight': 600,
            'font-variant-numeric': 'tabular-nums',
            'data-pub-fill': pubStroke,
          },
          h.label
        )
      );
    }
  }

  // Connected line (Residuals vs Run)
  if (connected && !lollipop && valid.length >= 2) {
    const sorted = [...valid].sort((a, b) => a.x - b.x);
    const dPath = sorted.map((p, i) => `${i === 0 ? 'M' : 'L'} ${xScale(p.x).toFixed(2)} ${yScale(p.y).toFixed(2)}`).join(' ');
    dataG.appendChild(
      el('path', {
        d: dPath,
        fill: 'none',
        stroke: theme.accent,
        'stroke-width': 1.35,
        opacity: 0.55,
        'data-pub-stroke': '#0284c7',
      })
    );
  }

  // Determine outer red limits for automatic outlier highlighting
  const posLimits = hLines.filter((h) => h.isLimit && h.value > 0).map((h) => h.value);
  const negLimits = hLines.filter((h) => h.isLimit && h.value < 0).map((h) => h.value);
  const maxPosLimit = posLimits.length ? Math.max(...posLimits) : Infinity;
  const minNegLimit = negLimits.length ? Math.min(...negLimits) : -Infinity;

  const baseY = yScale(clamp(0, yInfo.min, yInfo.max));
  const minRun = Math.min(...valid.map((p) => p.run));
  const runSpan = Math.max(1, Math.max(...valid.map((p) => p.run)) - minRun);

  for (const p of valid) {
    const cx = xScale(p.x);
    const cy = yScale(p.y);
    const exceedsOuter =
      p.isOutlier ||
      (Number.isFinite(maxPosLimit) && p.y > maxPosLimit) ||
      (Number.isFinite(minNegLimit) && p.y < minNegLimit);

    let fillCol = p.color;
    if (!fillCol) {
      if (exceedsOuter) fillCol = '#dc2626';
      else if (colorByRun) fillCol = getColormapColor(0.1 + 0.78 * ((p.run - minRun) / runSpan), 'design-expert');
      else fillCol = theme.accent;
    }
    const pubFill = p.color || (exceedsOuter ? '#dc2626' : colorByRun ? fillCol : '#0284c7');

    if (lollipop) {
      dataG.appendChild(
        el('line', {
          x1: cx,
          y1: baseY,
          x2: cx,
          y2: cy,
          stroke: fillCol,
          'stroke-width': exceedsOuter ? 2.2 : 1.7,
          opacity: 0.85,
          'data-pub-stroke': pubFill,
        })
      );
    }

    if (exceedsOuter) {
      dataG.appendChild(
        el('circle', {
          cx,
          cy,
          r: 7.5,
          fill: 'rgba(220,38,38,0.16)',
          stroke: '#dc2626',
          'stroke-width': 1.1,
        })
      );
    }

    const ptEl = el('circle', {
      class: 'svg2d-interactive',
      cx,
      cy,
      r: exceedsOuter ? 4.8 : 4.2,
      fill: fillCol,
      stroke: theme.name === 'dark' ? '#0f172a' : '#ffffff',
      'stroke-width': 1.25,
      'data-pub-fill': pubFill,
      'data-pub-stroke': '#ffffff',
    });

    const tipRows = [
      [xLabel, formatNum(p.x, 4)],
      [yLabel, formatNum(p.y, 4)],
    ];
    if (p.label) tipRows.unshift(['Label', p.label]);
    if (exceedsOuter) tipRows.push(['Status', 'Exceeds Limit']);

    bindTooltip(ptEl, tooltipHtml(`Run #${p.run} (Std #${p.std})`, tipRows), theme.name);

    if (typeof onPointClick === 'function') {
      ptEl.addEventListener('click', () => onPointClick(p.raw));
    }
    dataG.appendChild(ptEl);

    if (exceedsOuter) {
      dataG.appendChild(
        el(
          'text',
          {
            class: 'svg2d-halo',
            x: cx + 7,
            y: cy - 6,
            fill: '#dc2626',
            'font-size': 9.5,
            'font-weight': 700,
            'data-pub-fill': '#dc2626',
          },
          `#${p.run}`
        )
      );
    }
  }

  svg.appendChild(dataG);
  svg.appendChild(labelLayer);
  return svg;
}

// ============================================================================
// 9. Renderer 3: Box-Cox Power Transform Diagnostic Plot
// ============================================================================

export function renderBoxCoxPlot(container, boxCox, options = {}) {
  const title = options.title ?? 'Box-Cox Plot for Power Transforms';
  const lambdas = boxCox?.lambdas ?? [];
  const lnRes = boxCox?.ln_residuals ?? boxCox?.lnResiduals ?? [];
  const curLam = boxCox?.current_lambda ?? boxCox?.currentLambda ?? 1;
  const bestLam = boxCox?.best_lambda ?? boxCox?.bestLambda;
  const minLnRes = boxCox?.min_ln_residual ?? boxCox?.minLnResidual;
  const ciLow = boxCox?.ci_low ?? boxCox?.ciLow;
  const ciHigh = boxCox?.ci_high ?? boxCox?.ciHigh;
  const ciThresh = boxCox?.ci_threshold_ln_ss ?? boxCox?.ciThresholdLnSs;
  const recTransform = boxCox?.recommended_transform ?? boxCox?.recommendedTransform;

  const pts = [];
  for (let i = 0; i < Math.min(lambdas.length, lnRes.length); i++) {
    if (isFiniteNum(lambdas[i]) && isFiniteNum(lnRes[i])) {
      pts.push({ lam: lambdas[i], val: lnRes[i] });
    }
  }

  if (pts.length < 2) {
    return drawEmptyState(container, 'Box-Cox profile unavailable (requires positive responses)', {
      ...options,
      title,
    });
  }

  const width = options.width ?? 640;
  const height = options.height ?? 420;
  const { svg, defs, theme } = createSvgRoot(container, width, height, { ...options, title });

  const recLabel = formatTransformSpec(recTransform);
  const subtitle = `Recommended Transform: ${recLabel}`;
  const headerBottom = drawTitleHeader(svg, width, title, subtitle);

  // Compact KPI annotation strip below title so it never covers the Box-Cox U-curve
  const stripY = headerBottom + 2;
  const badges = [
    { k: 'Current λ', v: formatNum(curLam, 2), col: '#0284c7' },
    { k: 'Best λ', v: isFiniteNum(bestLam) ? formatNum(bestLam, 3) : '—', col: '#059669' },
    {
      k: '95% CI',
      v: isFiniteNum(ciLow) && isFiniteNum(ciHigh) ? `[${formatNum(ciLow, 2)}, ${formatNum(ciHigh, 2)}]` : '—',
      col: '#dc2626',
    },
    { k: 'Recommendation', v: recLabel, col: theme.ink },
  ];
  const badgeGap = 8;
  const totalStripW = width - 36;
  const badgeWidths = [92, 92, 134, totalStripW - 92 - 92 - 134 - badgeGap * 3];
  let bx = 18;
  badges.forEach((b, i) => {
    const bw = Math.max(84, badgeWidths[i]);
    svg.appendChild(el('rect', { class: 'svg2d-badge-bg', x: bx, y: stripY, width: bw, height: 34, rx: 6 }));
    svg.appendChild(
      el('rect', {
        x: bx + 6,
        y: stripY + 7,
        width: 3,
        height: 20,
        rx: 1.5,
        fill: b.col,
        'data-pub-fill': i === 3 ? '#0f172a' : b.col,
      })
    );
    svg.appendChild(el('text', { class: 'svg2d-badge-label', x: bx + 14, y: stripY + 14 }, b.k));
    svg.appendChild(
      el(
        'text',
        {
          class: 'svg2d-badge-value',
          x: bx + 14,
          y: stripY + 28,
          fill: i < 3 ? b.col : undefined,
          'data-pub-fill': i < 3 ? b.col : '#0f172a',
        },
        b.v
      )
    );
    bx += bw + badgeGap;
  });

  const xMinRaw = Math.min(-3, ...pts.map((p) => p.lam));
  const xMaxRaw = Math.max(3, ...pts.map((p) => p.lam));
  const xInfo = niceScale(xMinRaw, xMaxRaw, 7, { tight: true });

  const ys = pts.map((p) => p.val);
  if (isFiniteNum(ciThresh)) ys.push(ciThresh);
  const yInfo = niceScale(Math.min(...ys), Math.max(...ys), 6, { pad: 0.08 });

  const mLeft = computeLeftMargin(yInfo.ticks.map((v) => formatTick(v, yInfo.step)), 64);
  const mRight = 24;
  const mTop = stripY + 46;
  const mBottom = 48;
  const pw = width - mLeft - mRight;
  const ph = height - mTop - mBottom;

  const xScale = (v) => mLeft + ((v - xInfo.min) / (xInfo.max - xInfo.min)) * pw;
  const yScale = (v) => mTop + ph - ((v - yInfo.min) / (yInfo.max - yInfo.min)) * ph;

  drawCartesianFrame(svg, {
    x0: mLeft,
    y0: mTop,
    pw,
    ph,
    xScale,
    yScale,
    xTicks: xInfo.ticks,
    yTicks: yInfo.ticks,
    xTickFormat: (v) => formatTick(v, xInfo.step),
    yTickFormat: (v) => formatTick(v, yInfo.step),
    xLabel: 'Lambda (λ)',
    yLabel: 'Ln(Residual SS)',
  });

  const clipId = addClipRect(defs, mLeft, mTop, pw, ph);
  const dataG = el('g', { 'clip-path': `url(#${clipId})` });

  // Shaded 95% CI band
  if (isFiniteNum(ciLow) && isFiniteNum(ciHigh) && ciHigh > ciLow) {
    const cx1 = xScale(clamp(ciLow, xInfo.min, xInfo.max));
    const cx2 = xScale(clamp(ciHigh, xInfo.min, xInfo.max));
    dataG.appendChild(
      el('rect', {
        x: Math.min(cx1, cx2),
        y: mTop,
        width: Math.abs(cx2 - cx1),
        height: ph,
        fill: theme.emeraldSoft,
        'data-pub-fill': 'rgba(5,150,105,0.12)',
      })
    );
  }

  // Horizontal 95% CI threshold line
  if (isFiniteNum(ciThresh)) {
    const ty = yScale(ciThresh);
    dataG.appendChild(
      el('line', {
        x1: mLeft,
        y1: ty,
        x2: mLeft + pw,
        y2: ty,
        stroke: '#dc2626',
        'stroke-width': 1.5,
      })
    );
    dataG.appendChild(
      el(
        'text',
        {
          class: 'svg2d-halo',
          x: mLeft + 8,
          y: ty - 5,
          fill: '#dc2626',
          'font-size': 10,
          'font-weight': 700,
          'data-pub-fill': '#dc2626',
        },
        '95% CI Limit'
      )
    );
  }

  // Vertical dashed CI bounds
  for (const [val, lbl] of [
    [ciLow, isFiniteNum(ciLow) ? `Low ${formatNum(ciLow, 2)}` : ''],
    [ciHigh, isFiniteNum(ciHigh) ? `High ${formatNum(ciHigh, 2)}` : ''],
  ]) {
    if (!isFiniteNum(val) || val < xInfo.min || val > xInfo.max) continue;
    const vx = xScale(val);
    dataG.appendChild(
      el('line', {
        x1: vx,
        y1: mTop,
        x2: vx,
        y2: mTop + ph,
        stroke: '#dc2626',
        'stroke-width': 1.3,
        'stroke-dasharray': '5,3.5',
      })
    );
    dataG.appendChild(
      el(
        'text',
        {
          class: 'svg2d-halo',
          x: vx,
          y: mTop + ph - 7,
          'text-anchor': 'middle',
          fill: '#dc2626',
          'font-size': 9.5,
          'font-weight': 600,
          'data-pub-fill': '#dc2626',
        },
        lbl
      )
    );
  }

  // Vertical green line at Best Lambda
  if (isFiniteNum(bestLam) && bestLam >= xInfo.min && bestLam <= xInfo.max) {
    const bxPos = xScale(bestLam);
    dataG.appendChild(
      el('line', {
        x1: bxPos,
        y1: mTop,
        x2: bxPos,
        y2: mTop + ph,
        stroke: '#059669',
        'stroke-width': 1.75,
      })
    );
  }

  // Vertical blue line at Current Lambda
  if (isFiniteNum(curLam) && curLam >= xInfo.min && curLam <= xInfo.max) {
    const cxPos = xScale(curLam);
    dataG.appendChild(
      el('line', {
        x1: cxPos,
        y1: mTop,
        x2: cxPos,
        y2: mTop + ph,
        stroke: '#0284c7',
        'stroke-width': 1.75,
      })
    );
  }

  // Smooth profile curve
  const pathD = pts
    .map((p, i) => `${i === 0 ? 'M' : 'L'} ${xScale(p.lam).toFixed(2)} ${yScale(p.val).toFixed(2)}`)
    .join(' ');
  dataG.appendChild(
    el('path', {
      d: pathD,
      fill: 'none',
      stroke: theme.ink,
      'stroke-width': 2.3,
      'stroke-linejoin': 'round',
      'stroke-linecap': 'round',
      'data-pub-stroke': '#0f172a',
    })
  );

  // Markers for best_lambda and current_lambda on the curve
  const interpLnRes = (targetLam) => {
    let best = pts[0];
    let bestD = Infinity;
    for (const p of pts) {
      const d = Math.abs(p.lam - targetLam);
      if (d < bestD) {
        bestD = d;
        best = p;
      }
    }
    return best.val;
  };

  if (isFiniteNum(bestLam)) {
    const py = yScale(isFiniteNum(minLnRes) ? minLnRes : interpLnRes(bestLam));
    const dot = el('circle', {
      class: 'svg2d-interactive',
      cx: xScale(bestLam),
      cy: py,
      r: 5,
      fill: '#059669',
      stroke: '#ffffff',
      'stroke-width': 1.5,
    });
    bindTooltip(
      dot,
      tooltipHtml('Optimal Box-Cox λ', [
        ['Best λ', formatNum(bestLam, 4)],
        ['Min Ln(Res SS)', formatNum(isFiniteNum(minLnRes) ? minLnRes : interpLnRes(bestLam), 4)],
        ['Recommended', recLabel],
      ]),
      theme.name
    );
    dataG.appendChild(dot);
  }

  if (isFiniteNum(curLam)) {
    const cyVal = interpLnRes(curLam);
    const dot = el('circle', {
      class: 'svg2d-interactive',
      cx: xScale(curLam),
      cy: yScale(cyVal),
      r: 5,
      fill: '#0284c7',
      stroke: '#ffffff',
      'stroke-width': 1.5,
    });
    bindTooltip(
      dot,
      tooltipHtml('Current Transform', [
        ['Current λ', formatNum(curLam, 3)],
        ['Ln(Res SS)', formatNum(cyVal, 4)],
      ]),
      theme.name
    );
    dataG.appendChild(dot);
  }

  // Interactive hover tracker along the curve
  const hoverLine = el('line', {
    'data-export-ignore': 'true',
    x1: mLeft,
    y1: mTop,
    x2: mLeft,
    y2: mTop + ph,
    stroke: theme.inkMuted,
    'stroke-width': 1,
    'stroke-dasharray': '3,3',
    opacity: 0,
  });
  const hoverDot = el('circle', {
    'data-export-ignore': 'true',
    r: 4,
    fill: theme.accent,
    stroke: '#ffffff',
    'stroke-width': 1.2,
    opacity: 0,
  });
  dataG.appendChild(hoverLine);
  dataG.appendChild(hoverDot);

  const hitRect = el('rect', {
    'data-export-ignore': 'true',
    x: mLeft,
    y: mTop,
    width: pw,
    height: ph,
    fill: 'transparent',
    style: 'cursor: crosshair;',
  });
  hitRect.addEventListener('pointermove', (evt) => {
    const rect = svg.getBoundingClientRect();
    const sx = ((evt.clientX - rect.left) / rect.width) * width;
    const lam = xInfo.min + clamp((sx - mLeft) / pw, 0, 1) * (xInfo.max - xInfo.min);
    let nearest = pts[0];
    let minD = Infinity;
    for (const p of pts) {
      const d = Math.abs(p.lam - lam);
      if (d < minD) {
        minD = d;
        nearest = p;
      }
    }
    const px = xScale(nearest.lam);
    const py = yScale(nearest.val);
    hoverLine.setAttribute('x1', px);
    hoverLine.setAttribute('x2', px);
    hoverLine.setAttribute('opacity', '0.7');
    hoverDot.setAttribute('cx', px);
    hoverDot.setAttribute('cy', py);
    hoverDot.setAttribute('opacity', '1');
    showTooltip(
      evt,
      tooltipHtml('Box-Cox Profile', [
        ['Lambda (λ)', formatNum(nearest.lam, 3)],
        ['Ln(Residual SS)', formatNum(nearest.val, 4)],
      ]),
      theme.name
    );
  });
  hitRect.addEventListener('pointerleave', () => {
    hoverLine.setAttribute('opacity', '0');
    hoverDot.setAttribute('opacity', '0');
    hideTooltip();
  });

  svg.appendChild(dataG);
  svg.appendChild(hitRect);
  return svg;
}

// ============================================================================
// 10. Renderer 4: Half-Normal Probability Plot of Effects
// ============================================================================

const HALF_NORMAL_TICKS = [10, 20, 30, 50, 70, 80, 90, 95, 97, 99];

export function renderHalfNormalPlot(container, effectsReport, options = {}) {
  const effectsRaw = Array.isArray(effectsReport)
    ? effectsReport
    : effectsReport?.effects ?? [];
  const respName = effectsReport?.response_name ?? effectsReport?.responseName ?? '';
  const title = options.title ?? (respName ? `Half-Normal Plot — ${respName}` : 'Half-Normal Plot of Effects');
  const subtitle = options.subtitle ?? 'Click any term to toggle in model';
  const onToggleTerm = options.onToggleTerm ?? effectsReport?.onToggleTerm ?? null;
  const selectedSet = options.selectedTerms
    ? new Set(Array.isArray(options.selectedTerms) ? options.selectedTerms : [...options.selectedTerms])
    : null;

  const valid = effectsRaw
    .map((e, i) => {
      const absEff = isFiniteNum(e.abs_effect ?? e.absEffect)
        ? (e.abs_effect ?? e.absEffect)
        : Math.abs(e.effect ?? 0);
      if (!isFiniteNum(absEff)) return null;
      return {
        label: e.label ?? `T${i + 1}`,
        effect: e.effect ?? absEff,
        absEffect: absEff,
        stdEffect: e.std_effect ?? e.stdEffect,
        pctContrib: e.percent_contribution ?? e.percentContribution,
        prob: e.half_normal_prob ?? e.halfNormalProb,
        z: e.half_normal_z ?? e.halfNormalZ,
        isPositive: e.is_positive ?? e.isPositive ?? (e.effect ?? 0) >= 0,
        exceedsT: Boolean(e.exceeds_t_limit ?? e.exceedsTLimit),
        exceedsBonf: Boolean(e.exceeds_bonferroni ?? e.exceedsBonferroni),
        isAliased: Boolean(e.is_aliased ?? e.isAliased),
        raw: e,
      };
    })
    .filter(Boolean)
    .sort((a, b) => a.absEffect - b.absEffect);

  if (valid.length === 0) {
    return drawEmptyState(container, 'No factorial effects available for Half-Normal Plot', { ...options, title });
  }

  const m = valid.length;
  valid.forEach((p, idx) => {
    if (!isFiniteNum(p.prob)) p.prob = (100 * (idx + 0.5)) / m;
    if (!isFiniteNum(p.z)) p.z = normInv(0.5 + 0.5 * clamp(p.prob / 100, 1e-4, 1 - 1e-4));
  });

  const me = effectsReport?.me;
  const sme = effectsReport?.sme;
  const pse = effectsReport?.pse;

  const width = options.width ?? 640;
  const height = options.height ?? 420;
  const { svg, defs, theme } = createSvgRoot(container, width, height, { ...options, title });
  const headerBottom = drawTitleHeader(svg, width, title, subtitle);

  const maxX = Math.max(...valid.map((p) => p.absEffect), 1e-6);
  const xInfo = niceScale(0, maxX * 1.12, 7, { tight: true });
  const zMin = 0;
  const zMax = Math.max(normInv(0.5 + 0.5 * 0.992), ...valid.map((p) => p.z + 0.22));

  const yTicks = HALF_NORMAL_TICKS.map((pct) => ({
    value: normInv(0.5 + 0.5 * (pct / 100)),
    label: String(pct),
    emphasized: pct === 50,
  }));

  const mLeft = computeLeftMargin(yTicks.map((t) => t.label), 58);
  const mRight = 28;
  const mTop = Math.max(headerBottom + 10, 46);
  const mBottom = 52;
  const pw = width - mLeft - mRight;
  const ph = height - mTop - mBottom;

  const xScale = (v) => mLeft + ((v - xInfo.min) / (xInfo.max - xInfo.min)) * pw;
  const yScale = (z) => mTop + ph - ((z - zMin) / (zMax - zMin)) * ph;

  drawCartesianFrame(svg, {
    x0: mLeft,
    y0: mTop,
    pw,
    ph,
    xScale,
    yScale,
    xTicks: xInfo.ticks,
    yTicks,
    xTickFormat: (v) => formatTick(v, xInfo.step),
    xLabel: '|Standardized Effect|',
    yLabel: 'Half-Normal % Probability',
  });

  const clipId = addClipRect(defs, mLeft, mTop, pw, ph);
  const dataG = el('g', { 'clip-path': `url(#${clipId})` });

  // Origin-anchored noise reference line (red Design-Expert line through small inactive effects)
  const inactive = valid.filter((p) => !p.exceedsT && !p.exceedsBonf);
  const refPool = inactive.length >= 2 ? inactive : valid.slice(0, Math.max(2, Math.ceil(m * 0.6)));
  const sumXZ = refPool.reduce((a, p) => a + p.absEffect * p.z, 0);
  const sumXX = refPool.reduce((a, p) => a + p.absEffect * p.absEffect, 0);
  let slope = sumXX > 1e-12 ? sumXZ / sumXX : isFiniteNum(pse) && pse > 1e-12 ? 1 / pse : 1;
  if (!isFiniteNum(slope) || slope <= 0) slope = 1;

  const lineEndX = Math.min(xInfo.max, zMax / slope);
  const lineEndZ = Math.min(zMax, slope * lineEndX);
  dataG.appendChild(
    el('line', {
      x1: xScale(0),
      y1: yScale(0),
      x2: xScale(lineEndX),
      y2: yScale(lineEndZ),
      stroke: '#dc2626',
      'stroke-width': 1.75,
    })
  );

  // Optional ME / SME reference markers when within domain
  if (isFiniteNum(me) && me > 0 && me < xInfo.max) {
    const mx = xScale(me);
    dataG.appendChild(
      el('line', {
        x1: mx,
        y1: mTop,
        x2: mx,
        y2: mTop + ph,
        stroke: '#d97706',
        'stroke-width': 1.15,
        'stroke-dasharray': '5,3.5',
        opacity: 0.8,
      })
    );
    dataG.appendChild(
      el(
        'text',
        { class: 'svg2d-halo', x: mx + 4, y: mTop + 14, fill: '#d97706', 'font-size': 9.5, 'font-weight': 700 },
        `ME=${formatNum(me, 2)}`
      )
    );
  }
  if (isFiniteNum(sme) && sme > 0 && sme < xInfo.max) {
    const sx = xScale(sme);
    dataG.appendChild(
      el('line', {
        x1: sx,
        y1: mTop,
        x2: sx,
        y2: mTop + ph,
        stroke: '#dc2626',
        'stroke-width': 1.25,
        'stroke-dasharray': '3,2.5',
        opacity: 0.85,
      })
    );
    dataG.appendChild(
      el(
        'text',
        { class: 'svg2d-halo', x: sx + 4, y: mTop + 26, fill: '#dc2626', 'font-size': 9.5, 'font-weight': 700 },
        `SME=${formatNum(sme, 2)}`
      )
    );
  }

  // Render effect markers & collision-resolved labels
  const placedBoxes = [];
  for (const p of valid) {
    const cx = xScale(p.absEffect);
    const cy = yScale(p.z);
    const isActive = selectedSet ? selectedSet.has(p.label) : p.exceedsT || p.exceedsBonf;
    const fillCol = isActive
      ? p.exceedsBonf
        ? '#dc2626'
        : '#ea580c'
      : p.isPositive
        ? '#60a5fa'
        : '#3b82f6';
    const pubFill = isActive ? (p.exceedsBonf ? '#dc2626' : '#ea580c') : '#64748b';

    const gPt = el('g', { class: 'svg2d-interactive' });
    if (isActive) {
      gPt.appendChild(
        el('rect', {
          x: cx - 5.2,
          y: cy - 5.2,
          width: 10.4,
          height: 10.4,
          rx: 2,
          fill: fillCol,
          stroke: '#ffffff',
          'stroke-width': 1.4,
          'data-pub-fill': pubFill,
        })
      );
    } else {
      gPt.appendChild(
        el('circle', {
          cx,
          cy,
          r: 4,
          fill: fillCol,
          opacity: 0.82,
          stroke: theme.name === 'dark' ? '#0f172a' : '#ffffff',
          'stroke-width': 1,
          'data-pub-fill': pubFill,
          'data-pub-stroke': '#ffffff',
        })
      );
    }

    bindTooltip(
      gPt,
      tooltipHtml(`Term: ${p.label}${p.isAliased ? ' (Aliased)' : ''}`, [
        ['Effect', formatNum(p.effect, 4)],
        ['|Effect|', formatNum(p.absEffect, 4)],
        ['% Contribution', isFiniteNum(p.pctContrib) ? `${formatNum(p.pctContrib, 2)}%` : '—'],
        ['Half-Normal %', `${formatNum(p.prob, 1)}%`],
        ['Status', p.exceedsBonf ? 'Active (> SME)' : p.exceedsT ? 'Active (> ME)' : 'Error Pool'],
      ]),
      theme.name
    );

    if (typeof onToggleTerm === 'function') {
      gPt.addEventListener('click', () => onToggleTerm(p.raw));
    }
    dataG.appendChild(gPt);

    // Label active terms (and top terms) with collision avoidance
    if (isActive || p.absEffect > maxX * 0.45) {
      const lblW = estimateTextWidth(p.label, isActive ? 11 : 9.5) + 4;
      const lblH = 13;
      const candidates = [
        [cx - 8, cy - 6, 'end'],
        [cx + 8, cy - 5, 'start'],
        [cx - 8, cy + 12, 'end'],
        [cx + 8, cy + 12, 'start'],
        [cx, cy - 10, 'middle'],
      ];
      let chosen = candidates[0];
      for (const cand of candidates) {
        const [lx, ly, anc] = cand;
        const bx1 = anc === 'end' ? lx - lblW : anc === 'middle' ? lx - lblW / 2 : lx;
        const bx2 = bx1 + lblW;
        const by1 = ly - lblH + 2;
        const by2 = ly + 2;
        if (bx1 < mLeft + 2 || bx2 > mLeft + pw - 2 || by1 < mTop + 2 || by2 > mTop + ph - 2) continue;
        const collides = placedBoxes.some(
          (b) => !(bx2 < b.x1 || bx1 > b.x2 || by2 < b.y1 || by1 > b.y2)
        );
        if (!collides) {
          chosen = cand;
          placedBoxes.push({ x1: bx1, x2: bx2, y1: by1, y2: by2 });
          break;
        }
      }
      dataG.appendChild(
        el(
          'text',
          {
            class: 'svg2d-halo',
            x: chosen[0],
            y: chosen[1],
            'text-anchor': chosen[2],
            fill: isActive ? (p.exceedsBonf ? '#dc2626' : '#ea580c') : theme.inkMuted,
            'font-size': isActive ? 11 : 9.5,
            'font-weight': isActive ? 700 : 500,
            'pointer-events': 'none',
            'data-pub-fill': isActive ? (p.exceedsBonf ? '#dc2626' : '#ea580c') : '#475569',
          },
          p.label
        )
      );
    }
  }

  svg.appendChild(dataG);

  // Compact bottom-right legend
  const legW = 148;
  const legH = 44;
  const lx = mLeft + pw - legW - 8;
  const ly = mTop + ph - legH - 8;
  const legG = el('g');
  legG.appendChild(el('rect', { class: 'svg2d-legend-bg', x: lx, y: ly, width: legW, height: legH, rx: 6 }));
  legG.appendChild(el('rect', { x: lx + 10, y: ly + 10, width: 8, height: 8, rx: 1.5, fill: '#ea580c' }));
  legG.appendChild(el('text', { class: 'svg2d-legend-text', x: lx + 24, y: ly + 18 }, 'Active / Significant'));
  legG.appendChild(el('circle', { cx: lx + 14, cy: ly + 31, r: 4, fill: '#60a5fa', 'data-pub-fill': '#64748b' }));
  legG.appendChild(el('text', { class: 'svg2d-legend-text', x: lx + 24, y: ly + 35 }, 'Non-Active (Error)'));
  svg.appendChild(legG);

  return svg;
}

// ============================================================================
// 11. Renderer 5: Pareto Chart of Standardized Effects
// ============================================================================

export function renderParetoChart(container, effectsReport, options = {}) {
  const effectsRaw = Array.isArray(effectsReport)
    ? effectsReport
    : effectsReport?.effects ?? [];
  const respName = effectsReport?.response_name ?? effectsReport?.responseName ?? '';
  const title = options.title ?? (respName ? `Pareto Chart — ${respName}` : 'Pareto Chart of Effects');
  const usingLenth = Boolean(effectsReport?.using_lenth ?? effectsReport?.usingLenth);
  const onToggleTerm = options.onToggleTerm ?? effectsReport?.onToggleTerm ?? null;
  const maxBars = options.maxBars ?? 20;

  const hasStd = effectsRaw.some((e) => isFiniteNum(e.std_effect ?? e.stdEffect));
  const tLimit = hasStd
    ? (effectsReport?.t_limit ?? effectsReport?.tLimit)
    : (effectsReport?.me);
  const bonfLimit = hasStd
    ? (effectsReport?.bonferroni_limit ?? effectsReport?.bonferroniLimit)
    : (effectsReport?.sme);

  const items = effectsRaw
    .map((e, i) => {
      const val = hasStd
        ? (e.std_effect ?? e.stdEffect)
        : (e.abs_effect ?? e.absEffect ?? Math.abs(e.effect ?? 0));
      if (!isFiniteNum(val)) return null;
      return {
        label: e.label ?? `T${i + 1}`,
        val,
        effect: e.effect ?? val,
        pctContrib: e.percent_contribution ?? e.percentContribution,
        isPositive: e.is_positive ?? e.isPositive ?? (e.effect ?? 0) >= 0,
        exceedsT: Boolean(e.exceeds_t_limit ?? e.exceedsTLimit),
        exceedsBonf: Boolean(e.exceeds_bonferroni ?? e.exceedsBonferroni),
        raw: e,
      };
    })
    .filter(Boolean)
    .sort((a, b) => b.val - a.val)
    .slice(0, maxBars);

  if (items.length === 0) {
    return drawEmptyState(container, 'No effect magnitudes available for Pareto Chart', { ...options, title });
  }

  const width = options.width ?? 640;
  const barStep = 26;
  const mTop = 74;
  const mBottom = 48;
  const height = options.height ?? Math.max(320, mTop + mBottom + items.length * barStep + 12);

  const subtitle = usingLenth
    ? "Ranked by Lenth's Standardized Effect (|Effect| / PSE)"
    : 'Ranked by |t-Value| (Orange: Positive, Blue: Negative)';

  const { svg, defs, theme } = createSvgRoot(container, width, height, { ...options, title });
  drawTitleHeader(svg, width, title, subtitle);

  const maxData = Math.max(
    ...items.map((d) => d.val),
    isFiniteNum(tLimit) ? tLimit * 1.08 : 0,
    isFiniteNum(bonfLimit) ? bonfLimit * 1.08 : 0,
    1
  );
  const xInfo = niceScale(0, maxData * 1.08, 7, { tight: true });

  const mLeft = computeLeftMargin(items.map((d) => d.label), 66);
  const mRight = 54;
  const pw = width - mLeft - mRight;
  const ph = height - mTop - mBottom;

  const xScale = (v) => mLeft + (v / xInfo.max) * pw;

  // Background + vertical gridlines
  svg.appendChild(el('rect', { class: 'svg2d-plot-bg', x: mLeft, y: mTop, width: pw, height: ph }));

  for (const tk of xInfo.ticks) {
    const px = xScale(tk);
    svg.appendChild(el('line', { class: 'svg2d-grid-line', x1: px, y1: mTop, x2: px, y2: mTop + ph }));
    svg.appendChild(el('line', { class: 'svg2d-tick-line', x1: px, y1: mTop + ph, x2: px, y2: mTop + ph + 5 }));
    svg.appendChild(
      el(
        'text',
        { class: 'svg2d-tick-label', x: px, y: mTop + ph + 18, 'text-anchor': 'middle' },
        formatTick(tk, xInfo.step)
      )
    );
  }
  svg.appendChild(
    el('path', { class: 'svg2d-axis-line', d: `M ${mLeft} ${mTop} L ${mLeft} ${mTop + ph} L ${mLeft + pw} ${mTop + ph}` })
  );
  svg.appendChild(
    el(
      'text',
      { class: 'svg2d-axis-label', x: mLeft + pw / 2, y: height - 10, 'text-anchor': 'middle' },
      hasStd ? '|t-Value| (Standardized Effect)' : '|Effect|'
    )
  );

  // Legend top-right
  const legG = el('g');
  const lx = width - 230;
  const ly = 14;
  legG.appendChild(el('rect', { x: lx, y: ly, width: 10, height: 10, rx: 2, fill: '#f97316' }));
  legG.appendChild(el('text', { class: 'svg2d-legend-text', x: lx + 14, y: ly + 9 }, 'Positive Effect'));
  legG.appendChild(el('rect', { x: lx + 108, y: ly, width: 10, height: 10, rx: 2, fill: '#2563eb' }));
  legG.appendChild(el('text', { class: 'svg2d-legend-text', x: lx + 122, y: ly + 9 }, 'Negative Effect'));
  svg.appendChild(legG);

  const clipId = addClipRect(defs, mLeft, mTop, pw, ph);
  const barsG = el('g', { 'clip-path': `url(#${clipId})` });

  const rowH = ph / items.length;
  const barH = clamp(rowH * 0.68, 10, 22);

  items.forEach((item, idx) => {
    const cy = mTop + (idx + 0.5) * rowH;
    const bw = Math.max(1.5, xScale(item.val) - mLeft);
    const fillCol = item.isPositive ? '#f97316' : '#2563eb';

    // Term label on Y-axis
    svg.appendChild(
      el(
        'text',
        {
          class: 'svg2d-tick-label',
          x: mLeft - 8,
          y: cy + 3.5,
          'text-anchor': 'end',
          'font-weight': item.exceedsT ? 700 : 500,
          fill: item.exceedsT ? theme.ink : undefined,
          'data-pub-fill': item.exceedsT ? '#0f172a' : '#475569',
        },
        item.label
      )
    );

    const rect = el('rect', {
      class: 'svg2d-interactive',
      x: mLeft,
      y: cy - barH / 2,
      width: bw,
      height: barH,
      rx: 3,
      fill: fillCol,
      opacity: item.exceedsT ? 0.95 : 0.72,
    });
    bindTooltip(
      rect,
      tooltipHtml(`Term: ${item.label}`, [
        [hasStd ? '|t-Value|' : '|Effect|', formatNum(item.val, 3)],
        ['Signed Effect', formatNum(item.effect, 4)],
        ['Sign', item.isPositive ? 'Positive (+)' : 'Negative (−)'],
        ['% Contribution', isFiniteNum(item.pctContrib) ? `${formatNum(item.pctContrib, 2)}%` : '—'],
      ]),
      theme.name
    );
    if (typeof onToggleTerm === 'function') {
      rect.addEventListener('click', () => onToggleTerm(item.raw));
    }
    barsG.appendChild(rect);

    // Value label at bar tip
    svg.appendChild(
      el(
        'text',
        {
          class: 'svg2d-tick-label',
          x: mLeft + bw + 5,
          y: cy + 3.5,
          'text-anchor': 'start',
          'font-size': 9.8,
        },
        formatNum(item.val, 2)
      )
    );
  });

  svg.appendChild(barsG);

  // Vertical limit lines (t-Value Limit / ME & Bonferroni Limit / SME)
  const drawLimit = (val, label, color, dashed, labelOffsetY) => {
    if (!isFiniteNum(val) || val <= 0 || val > xInfo.max) return;
    const lxPos = xScale(val);
    svg.appendChild(
      el('line', {
        x1: lxPos,
        y1: mTop - 4,
        x2: lxPos,
        y2: mTop + ph,
        stroke: color,
        'stroke-width': dashed ? 1.6 : 1.9,
        'stroke-dasharray': dashed ? '6,3.5' : null,
      })
    );
    svg.appendChild(
      el(
        'text',
        {
          x: lxPos,
          y: mTop - labelOffsetY,
          'text-anchor': lxPos > mLeft + pw - 75 ? 'end' : 'middle',
          fill: color,
          'font-size': 9.8,
          'font-weight': 700,
          'data-pub-fill': color,
        },
        `${label} (${formatNum(val, 2)})`
      )
    );
  };

  drawLimit(tLimit, usingLenth ? 'ME / t-Limit' : 't-Value Limit', '#0284c7', true, 18);
  drawLimit(bonfLimit, usingLenth ? 'SME / Bonferroni' : 'Bonferroni Limit', '#dc2626', false, 6);

  return svg;
}

// ============================================================================
// 12. Renderer 6: Color Map of Correlations (Design Evaluation Heatmap)
// ============================================================================

export function renderColorMap(container, data, options = {}) {
  const labels = data?.labels ?? [];
  const signedMat = data?.matrix ?? [];
  const absMat = data?.abs_matrix ?? data?.absMatrix ?? null;
  const title = data?.title ?? options.title ?? 'Color Map of Correlations';
  const subtitle = data?.subtitle ?? options.subtitle ?? 'Absolute Pearson correlation |r| between model columns';

  const n = labels.length;
  if (n === 0 || signedMat.length === 0) {
    return drawEmptyState(container, 'No correlation matrix available', { ...options, title });
  }

  const maxLblLen = labels.reduce((m, s) => Math.max(m, String(s).length), 2);
  const labelMargin = clamp(maxLblLen * 6.8 + 20, 56, 130);
  const topLabelSpace = clamp(maxLblLen * 5.2 + 24, 46, 98);
  const cellSize = clamp(Math.floor(380 / n), 14, 46);
  const gridPx = cellSize * n;
  const cbarArea = 76;

  const mLeft = labelMargin;
  const mTop = 44 + topLabelSpace;
  const mRight = cbarArea + 18;
  const mBottom = 26;
  const width = options.width ?? Math.max(460, mLeft + gridPx + mRight);
  const height = options.height ?? Math.max(380, mTop + gridPx + mBottom);

  const { svg, defs, theme } = createSvgRoot(container, width, height, { ...options, title });
  drawTitleHeader(svg, width, title, subtitle);

  // Center grid inside available canvas
  const availW = width - mLeft - mRight;
  const availH = height - mTop - mBottom;
  const actualCell = Math.min(availW, availH) / n;
  const actualGrid = actualCell * n;
  const gx0 = mLeft + (availW - actualGrid) / 2;
  const gy0 = mTop + (availH - actualGrid) / 2;

  const showNums = n <= 12 && actualCell >= 24;
  const tickFontSize = clamp(actualCell * 0.42, 8.5, 11);

  const cellsG = el('g');
  for (let i = 0; i < n; i++) {
    // Row label (left)
    svg.appendChild(
      el(
        'text',
        {
          class: 'svg2d-tick-label',
          x: gx0 - 7,
          y: gy0 + (i + 0.5) * actualCell + tickFontSize * 0.35,
          'text-anchor': 'end',
          'font-size': tickFontSize,
          'font-weight': 600,
        },
        labels[i]
      )
    );

    // Column label (top rotated -45 deg)
    const cxCol = gx0 + (i + 0.5) * actualCell;
    const cyCol = gy0 - 7;
    svg.appendChild(
      el(
        'text',
        {
          class: 'svg2d-tick-label',
          x: cxCol,
          y: cyCol,
          'text-anchor': 'start',
          'font-size': tickFontSize,
          'font-weight': 600,
          transform: `rotate(-45, ${cxCol}, ${cyCol})`,
        },
        labels[i]
      )
    );

    for (let j = 0; j < n; j++) {
      const rSigned = signedMat[i]?.[j];
      const rAbs = absMat ? absMat[i]?.[j] : isFiniteNum(rSigned) ? Math.abs(rSigned) : NaN;
      const val = isFiniteNum(rAbs) ? clamp(rAbs, 0, 1) : 0;
      const [cr, cg, cb] = getColormapRgb(val, 'correlation');
      const fillCol = `rgb(${cr},${cg},${cb})`;

      const x = gx0 + j * actualCell;
      const y = gy0 + i * actualCell;

      const cell = el('rect', {
        class: 'svg2d-interactive',
        x,
        y,
        width: actualCell,
        height: actualCell,
        fill: fillCol,
        stroke: theme.name === 'dark' ? 'rgba(15,23,42,0.55)' : '#ffffff',
        'stroke-width': n > 16 ? 0.5 : 1,
        'data-pub-stroke': '#ffffff',
      });

      const status =
        i === j
          ? 'Diagonal (self)'
          : val > 0.999
            ? 'Aliased / Confounded'
            : val > 0.5
              ? 'Strong correlation'
              : val > 0.1
                ? 'Mild correlation'
                : 'Orthogonal';

      bindTooltip(
        cell,
        tooltipHtml(`${labels[i]} × ${labels[j]}`, [
          ['Signed r', isFiniteNum(rSigned) ? formatNum(rSigned, 4) : '—'],
          ['Absolute |r|', formatNum(val, 4)],
          ['Assessment', status],
        ]),
        theme.name
      );
      cellsG.appendChild(cell);

      if (showNums) {
        const textCol = contrastTextColor(cr, cg, cb);
        cellsG.appendChild(
          el(
            'text',
            {
              x: x + actualCell / 2,
              y: y + actualCell / 2 + 3.5,
              'text-anchor': 'middle',
              fill: textCol,
              'font-size': clamp(actualCell * 0.30, 8.5, 10.5),
              'font-weight': 600,
              'font-variant-numeric': 'tabular-nums',
              'pointer-events': 'none',
            },
            val.toFixed(2)
          )
        );
      }
    }
  }
  svg.appendChild(cellsG);

  // Outer border around heatmap
  svg.appendChild(
    el('rect', {
      x: gx0,
      y: gy0,
      width: actualGrid,
      height: actualGrid,
      fill: 'none',
      stroke: theme.axis,
      'stroke-width': 1.2,
      'data-pub-stroke': '#334155',
    })
  );

  // Vertical Colorbar Legend
  drawVerticalColorbar(svg, defs, {
    x: gx0 + actualGrid + 18,
    y: gy0,
    width: 15,
    height: actualGrid,
    min: 0,
    max: 1,
    colormap: 'correlation',
    label: '|r|',
    ticks: [0, 0.25, 0.5, 0.75, 1.0],
  });

  return svg;
}

// ============================================================================
// 13. Renderer 7: Fraction of Design Space (FDS) Curve
// ============================================================================

export function renderFdsPlot(container, fds, options = {}) {
  const title = options.title ?? 'Fraction of Design Space (FDS) Graph';
  const fracArr = fds?.fraction ?? [];
  const seArr = fds?.se_values ?? fds?.seValues ?? [];
  const minSe = fds?.min_se ?? fds?.minSe;
  const medianSe = fds?.median_se ?? fds?.medianSe;
  const se80 = fds?.se_at_80pct ?? fds?.seAt80pct;
  const maxSe = fds?.max_se ?? fds?.maxSe;

  const pts = [];
  for (let i = 0; i < Math.min(fracArr.length, seArr.length); i++) {
    if (isFiniteNum(fracArr[i]) && isFiniteNum(seArr[i])) {
      pts.push({ f: fracArr[i], se: seArr[i] });
    }
  }
  if (pts.length < 2) {
    return drawEmptyState(container, 'No FDS curve data available', { ...options, title });
  }

  const width = options.width ?? 640;
  const height = options.height ?? 410;
  const { svg, defs, theme } = createSvgRoot(container, width, height, { ...options, title });
  const headerBottom = drawTitleHeader(
    svg,
    width,
    title,
    options.subtitle ?? 'Relative Prediction Standard Error across the Design Region'
  );

  const yVals = pts.map((p) => p.se);
  const yMinRaw = Math.min(0, ...yVals);
  const yMaxRaw = Math.max(...yVals, isFiniteNum(se80) ? se80 : 0);
  const yInfo = niceScale(yMinRaw, yMaxRaw, 7, { pad: 0.08 });
  const xTicks = [0, 0.2, 0.4, 0.6, 0.8, 1.0];

  const mLeft = computeLeftMargin(yInfo.ticks.map((v) => formatTick(v, yInfo.step)), 62);
  const mRight = 26;
  const mTop = Math.max(headerBottom + 10, 48);
  const mBottom = 50;
  const pw = width - mLeft - mRight;
  const ph = height - mTop - mBottom;

  const xScale = (f) => mLeft + clamp(f, 0, 1) * pw;
  const yScale = (se) => mTop + ph - ((se - yInfo.min) / (yInfo.max - yInfo.min)) * ph;

  drawCartesianFrame(svg, {
    x0: mLeft,
    y0: mTop,
    pw,
    ph,
    xScale,
    yScale,
    xTicks,
    yTicks: yInfo.ticks,
    xTickFormat: (v) => v.toFixed(1),
    yTickFormat: (v) => formatTick(v, yInfo.step),
    xLabel: 'Fraction of Design Space',
    yLabel: 'Std Error Mean (Relative SE)',
  });

  const clipId = addClipRect(defs, mLeft, mTop, pw, ph);
  const dataG = el('g', { 'clip-path': `url(#${clipId})` });

  // Soft gradient fill under curve
  const areaGradId = uid('svg2d-fds-area');
  const grad = el('linearGradient', { id: areaGradId, x1: '0%', y1: '0%', x2: '0%', y2: '100%' });
  grad.appendChild(el('stop', { offset: '0%', 'stop-color': '#0284c7', 'stop-opacity': '0.32' }));
  grad.appendChild(el('stop', { offset: '100%', 'stop-color': '#0284c7', 'stop-opacity': '0.03' }));
  defs.appendChild(grad);

  const lineCmds = pts.map((p, i) => `${i === 0 ? 'M' : 'L'} ${xScale(p.f).toFixed(2)} ${yScale(p.se).toFixed(2)}`).join(' ');
  const areaD = `${lineCmds} L ${xScale(pts[pts.length - 1].f).toFixed(2)} ${(mTop + ph).toFixed(2)} L ${xScale(pts[0].f).toFixed(2)} ${(mTop + ph).toFixed(2)} Z`;

  dataG.appendChild(el('path', { d: areaD, fill: `url(#${areaGradId})` }));
  dataG.appendChild(
    el('path', {
      d: lineCmds,
      fill: 'none',
      stroke: theme.accent,
      'stroke-width': 2.5,
      'stroke-linejoin': 'round',
      'data-pub-stroke': '#0284c7',
    })
  );

  // Interpolate SE at FDS = 0.80 and 0.50 if not explicitly supplied
  const sampleAt = (targetF) => {
    for (let i = 0; i < pts.length - 1; i++) {
      if (targetF >= pts[i].f && targetF <= pts[i + 1].f) {
        const span = Math.max(1e-9, pts[i + 1].f - pts[i].f);
        const t = (targetF - pts[i].f) / span;
        return pts[i].se + t * (pts[i + 1].se - pts[i].se);
      }
    }
    return pts[pts.length - 1].se;
  };
  const v80 = isFiniteNum(se80) ? se80 : sampleAt(0.8);
  const v50 = isFiniteNum(medianSe) ? medianSe : sampleAt(0.5);
  const vMin = isFiniteNum(minSe) ? minSe : pts[0].se;
  const vMax = isFiniteNum(maxSe) ? maxSe : pts[pts.length - 1].se;

  // FDS = 0.80 signature crosshairs
  const x80 = xScale(0.8);
  const y80 = yScale(v80);
  dataG.appendChild(
    el('line', {
      x1: x80,
      y1: mTop + ph,
      x2: x80,
      y2: y80,
      stroke: '#dc2626',
      'stroke-width': 1.5,
      'stroke-dasharray': '5,3.5',
    })
  );
  dataG.appendChild(
    el('line', {
      x1: mLeft,
      y1: y80,
      x2: x80,
      y2: y80,
      stroke: '#dc2626',
      'stroke-width': 1.5,
      'stroke-dasharray': '5,3.5',
    })
  );
  dataG.appendChild(
    el('circle', {
      cx: x80,
      cy: y80,
      r: 5,
      fill: '#dc2626',
      stroke: '#ffffff',
      'stroke-width': 1.6,
    })
  );
  dataG.appendChild(
    el(
      'text',
      {
        class: 'svg2d-halo',
        x: x80 - 8,
        y: y80 - 9,
        'text-anchor': 'end',
        fill: '#dc2626',
        'font-size': 10.5,
        'font-weight': 700,
        'data-pub-fill': '#dc2626',
      },
      `FDS 0.80 → SE = ${formatNum(v80, 3)}`
    )
  );

  // Subtle FDS = 0.50 median dot
  dataG.appendChild(
    el('circle', {
      cx: xScale(0.5),
      cy: yScale(v50),
      r: 3.6,
      fill: '#059669',
      stroke: '#ffffff',
      'stroke-width': 1.3,
    })
  );

  // Summary box in upper-left (always open above monotonically rising FDS curve)
  const boxX = mLeft + 12;
  const boxY = mTop + 12;
  const boxW = 166;
  const boxH = 82;
  dataG.appendChild(el('rect', { class: 'svg2d-legend-bg', x: boxX, y: boxY, width: boxW, height: boxH, rx: 7 }));
  const statLines = [
    ['SE @ 80% FDS', formatNum(v80, 4), '#dc2626'],
    ['Median SE (50%)', formatNum(v50, 4), '#059669'],
    ['Min SE', formatNum(vMin, 4), theme.inkSecondary],
    ['Max SE', formatNum(vMax, 4), theme.inkSecondary],
  ];
  statLines.forEach(([k, v, col], idx) => {
    const sy = boxY + 18 + idx * 17;
    dataG.appendChild(el('text', { class: 'svg2d-legend-text', x: boxX + 10, y: sy, 'font-size': 10 }, k));
    dataG.appendChild(
      el(
        'text',
        {
          x: boxX + boxW - 10,
          y: sy,
          'text-anchor': 'end',
          fill: col,
          'font-size': 10.5,
          'font-weight': 700,
          'font-variant-numeric': 'tabular-nums',
          'data-pub-fill': idx < 2 ? col : '#0f172a',
        },
        v
      )
    );
  });

  // Interactive hover scrubber
  const hoverLine = el('line', {
    'data-export-ignore': 'true',
    x1: mLeft,
    y1: mTop,
    x2: mLeft,
    y2: mTop + ph,
    stroke: theme.inkMuted,
    'stroke-width': 1,
    'stroke-dasharray': '3,3',
    opacity: 0,
  });
  const hoverDot = el('circle', {
    'data-export-ignore': 'true',
    r: 4.5,
    fill: theme.accent,
    stroke: '#ffffff',
    'stroke-width': 1.4,
    opacity: 0,
  });
  dataG.appendChild(hoverLine);
  dataG.appendChild(hoverDot);

  const hitRect = el('rect', {
    'data-export-ignore': 'true',
    x: mLeft,
    y: mTop,
    width: pw,
    height: ph,
    fill: 'transparent',
    style: 'cursor: crosshair;',
  });
  hitRect.addEventListener('pointermove', (evt) => {
    const rect = svg.getBoundingClientRect();
    const sx = ((evt.clientX - rect.left) / rect.width) * width;
    const f = clamp((sx - mLeft) / pw, 0, 1);
    const se = sampleAt(f);
    const px = xScale(f);
    const py = yScale(se);
    hoverLine.setAttribute('x1', px);
    hoverLine.setAttribute('x2', px);
    hoverLine.setAttribute('opacity', '0.7');
    hoverDot.setAttribute('cx', px);
    hoverDot.setAttribute('cy', py);
    hoverDot.setAttribute('opacity', '1');
    showTooltip(
      evt,
      tooltipHtml('Fraction of Design Space', [
        ['FDS', `${(f * 100).toFixed(1)}% (${f.toFixed(3)})`],
        ['Relative SE', formatNum(se, 4)],
      ]),
      theme.name
    );
  });
  hitRect.addEventListener('pointerleave', () => {
    hoverLine.setAttribute('opacity', '0');
    hoverDot.setAttribute('opacity', '0');
    hideTooltip();
  });

  svg.appendChild(dataG);
  svg.appendChild(hitRect);
  return svg;
}

// ============================================================================
// 14. Renderer 8: One-Factor Model Graph (Numeric Curve + CI / Categoric LSD)
// ============================================================================

export function renderOneFactorPlot(container, graph, options = {}) {
  const isCat = Boolean(graph?.is_categoric ?? graph?.isCategoric);
  const fId = graph?.factor_id ?? graph?.factorId ?? '';
  const fName = graph?.factor_name ?? graph?.factorName ?? 'Factor';
  const fUnits = graph?.factor_units ?? graph?.factorUnits ?? '';
  const rName = graph?.response_name ?? graph?.responseName ?? 'Response';
  const rUnits = graph?.response_units ?? graph?.responseUnits ?? '';
  const alpha = isFiniteNum(graph?.alpha) ? graph.alpha : 0.05;
  const confPct = Math.round((1 - alpha) * 100);
  const numPts = graph?.numeric_points ?? graph?.numericPoints ?? [];
  const catPts = graph?.categoric_points ?? graph?.categoricPoints ?? [];
  const designPts = graph?.design_points ?? graph?.designPoints ?? [];
  const lsdHalf = graph?.lsd_half_width ?? graph?.lsdHalfWidth;

  const xLabel = options.xLabel ?? formatAxisLabel(fId, fName, fUnits);
  const yLabel = options.yLabel ?? formatAxisLabel('', rName, rUnits);
  const title = options.title ?? `One Factor: ${rName} vs ${fName}`;
  const subtitle =
    options.subtitle ??
    (isCat
      ? `Predicted Means with ${confPct}% CI & LSD Comparison Bars`
      : `Model Prediction with ${confPct}% Confidence Band`);

  if ((!isCat && numPts.length < 2) || (isCat && catPts.length === 0)) {
    return drawEmptyState(container, 'No One-Factor prediction data available', { ...options, title });
  }

  const width = options.width ?? 640;
  const height = options.height ?? 420;
  const { svg, defs, theme } = createSvgRoot(container, width, height, { ...options, title });
  const headerBottom = drawTitleHeader(svg, width, title, subtitle);

  const allY = [];
  if (isCat) {
    for (const p of catPts) {
      if (isFiniteNum(p.predicted)) allY.push(p.predicted);
      if (isFiniteNum(p.ci_low)) allY.push(p.ci_low);
      if (isFiniteNum(p.ci_high)) allY.push(p.ci_high);
      if (isFiniteNum(p.lsd_low)) allY.push(p.lsd_low);
      if (isFiniteNum(p.lsd_high)) allY.push(p.lsd_high);
    }
  } else {
    for (const p of numPts) {
      if (isFiniteNum(p.predicted)) allY.push(p.predicted);
      if (isFiniteNum(p.ci_low)) allY.push(p.ci_low);
      if (isFiniteNum(p.ci_high)) allY.push(p.ci_high);
    }
  }
  for (const dp of designPts) {
    if (isFiniteNum(dp.y_actual ?? dp.yActual)) allY.push(dp.y_actual ?? dp.yActual);
  }

  if (allY.length === 0) {
    return drawEmptyState(container, 'Predicted values are non-finite', { ...options, title });
  }

  const yInfo = niceScale(Math.min(...allY), Math.max(...allY), 7, { pad: 0.08 });
  const mLeft = computeLeftMargin(yInfo.ticks.map((v) => formatTick(v, yInfo.step)), 64);
  const mRight = 26;
  const mTop = Math.max(headerBottom + 12, 48);
  const rotateCat = isCat && catPts.length > 5;
  const mBottom = rotateCat ? 70 : 54;
  const pw = width - mLeft - mRight;
  const ph = height - mTop - mBottom;
  const yScale = (v) => mTop + ph - ((v - yInfo.min) / (yInfo.max - yInfo.min)) * ph;

  if (!isCat) {
    const valid = numPts.filter((p) => isFiniteNum(p.x_actual) && isFiniteNum(p.predicted));
    const xs = valid.map((p) => p.x_actual);
    const xInfo = niceScale(Math.min(...xs), Math.max(...xs), 7, { tight: true });
    const xScale = (v) => mLeft + ((v - xInfo.min) / Math.max(1e-12, xInfo.max - xInfo.min)) * pw;

    drawCartesianFrame(svg, {
      x0: mLeft,
      y0: mTop,
      pw,
      ph,
      xScale,
      yScale,
      xTicks: xInfo.ticks,
      yTicks: yInfo.ticks,
      xTickFormat: (v) => formatTick(v, xInfo.step),
      yTickFormat: (v) => formatTick(v, yInfo.step),
      xLabel,
      yLabel,
    });

    const clipId = addClipRect(defs, mLeft, mTop, pw, ph);
    const dataG = el('g', { 'clip-path': `url(#${clipId})` });

    // Shaded 95% CI band + dashed bounds
    const ciValid = valid.filter((p) => isFiniteNum(p.ci_low) && isFiniteNum(p.ci_high));
    if (ciValid.length >= 2) {
      const upperCmds = ciValid.map((p, i) => `${i === 0 ? 'M' : 'L'} ${xScale(p.x_actual).toFixed(2)} ${yScale(p.ci_high).toFixed(2)}`);
      const lowerRev = [...ciValid]
        .reverse()
        .map((p) => `L ${xScale(p.x_actual).toFixed(2)} ${yScale(p.ci_low).toFixed(2)}`);
      dataG.appendChild(
        el('path', {
          d: `${upperCmds.join(' ')} ${lowerRev.join(' ')} Z`,
          fill: theme.accentSoft,
          'data-pub-fill': 'rgba(2,132,199,0.14)',
        })
      );
      const lowerCmds = ciValid.map((p, i) => `${i === 0 ? 'M' : 'L'} ${xScale(p.x_actual).toFixed(2)} ${yScale(p.ci_low).toFixed(2)}`);
      for (const dStr of [upperCmds.join(' '), lowerCmds.join(' ')]) {
        dataG.appendChild(
          el('path', {
            d: dStr,
            fill: 'none',
            stroke: theme.accent,
            'stroke-width': 1.25,
            'stroke-dasharray': '5,3.5',
            opacity: 0.85,
            'data-pub-stroke': '#0284c7',
          })
        );
      }
    }

    // Main prediction curve
    const predD = valid
      .map((p, i) => `${i === 0 ? 'M' : 'L'} ${xScale(p.x_actual).toFixed(2)} ${yScale(p.predicted).toFixed(2)}`)
      .join(' ');
    dataG.appendChild(
      el('path', {
        d: predD,
        fill: 'none',
        stroke: theme.ink,
        'stroke-width': 2.4,
        'stroke-linejoin': 'round',
        'data-pub-stroke': '#0f172a',
      })
    );

    // Overlaid design points
    for (const dp of designPts) {
      const xVal = dp.x_actual ?? dp.xActual;
      const yVal = dp.y_actual ?? dp.yActual;
      if (!isFiniteNum(xVal) || !isFiniteNum(yVal)) continue;
      const dot = el('circle', {
        class: 'svg2d-interactive',
        cx: xScale(xVal),
        cy: yScale(yVal),
        r: 4.8,
        fill: '#dc2626',
        stroke: '#ffffff',
        'stroke-width': 1.4,
      });
      bindTooltip(
        dot,
        tooltipHtml(`Design Point (Std #${dp.std_order ?? dp.stdOrder ?? '?'})`, [
          [fName, formatNum(xVal, 4)],
          [`Actual ${rName}`, formatNum(yVal, 4)],
          ['Predicted', formatNum(dp.y_predicted ?? dp.yPredicted, 4)],
        ]),
        theme.name
      );
      dataG.appendChild(dot);
    }

    // Hover scrubber on curve
    const hoverLine = el('line', {
      'data-export-ignore': 'true',
      x1: mLeft,
      y1: mTop,
      x2: mLeft,
      y2: mTop + ph,
      stroke: theme.inkMuted,
      'stroke-width': 1,
      'stroke-dasharray': '3,3',
      opacity: 0,
    });
    const hoverDot = el('circle', {
      'data-export-ignore': 'true',
      r: 4.5,
      fill: theme.accent,
      stroke: '#ffffff',
      'stroke-width': 1.5,
      opacity: 0,
    });
    dataG.appendChild(hoverLine);
    dataG.appendChild(hoverDot);

    const hitRect = el('rect', {
      'data-export-ignore': 'true',
      x: mLeft,
      y: mTop,
      width: pw,
      height: ph,
      fill: 'transparent',
      style: 'cursor: crosshair;',
    });
    hitRect.addEventListener('pointermove', (evt) => {
      const rect = svg.getBoundingClientRect();
      const sx = ((evt.clientX - rect.left) / rect.width) * width;
      const xVal = xInfo.min + clamp((sx - mLeft) / pw, 0, 1) * (xInfo.max - xInfo.min);
      let nearest = valid[0];
      let minD = Infinity;
      for (const p of valid) {
        const d = Math.abs(p.x_actual - xVal);
        if (d < minD) {
          minD = d;
          nearest = p;
        }
      }
      const px = xScale(nearest.x_actual);
      const py = yScale(nearest.predicted);
      hoverLine.setAttribute('x1', px);
      hoverLine.setAttribute('x2', px);
      hoverLine.setAttribute('opacity', '0.65');
      hoverDot.setAttribute('cx', px);
      hoverDot.setAttribute('cy', py);
      hoverDot.setAttribute('opacity', '1');
      showTooltip(
        evt,
        tooltipHtml(`${fName} = ${formatNum(nearest.x_actual, 4)}${fUnits ? ' ' + fUnits : ''}`, [
          ['Predicted', `${formatNum(nearest.predicted, 4)}${rUnits ? ' ' + rUnits : ''}`],
          [`${confPct}% CI Low`, formatNum(nearest.ci_low, 4)],
          [`${confPct}% CI High`, formatNum(nearest.ci_high, 4)],
        ]),
        theme.name
      );
    });
    hitRect.addEventListener('pointerleave', () => {
      hoverLine.setAttribute('opacity', '0');
      hoverDot.setAttribute('opacity', '0');
      hideTooltip();
    });

    svg.appendChild(dataG);
    svg.appendChild(hitRect);
  } else {
    // Categoric One-Factor Plot: Point estimates + 95% CI whiskers + LSD comparison I-bars
    const nCat = catPts.length;
    const xScale = (idx) => mLeft + ((idx + 0.5) / nCat) * pw;
    const xTicks = catPts.map((p, idx) => ({ value: idx, label: p.level }));

    drawCartesianFrame(svg, {
      x0: mLeft,
      y0: mTop,
      pw,
      ph,
      xScale,
      yScale,
      xTicks,
      yTicks: yInfo.ticks,
      yTickFormat: (v) => formatTick(v, yInfo.step),
      xLabel,
      yLabel,
      xGrid: false,
      xTickRotate: rotateCat ? -30 : 0,
    });

    const clipId = addClipRect(defs, mLeft, mTop, pw, ph);
    const dataG = el('g', { 'clip-path': `url(#${clipId})` });

    // Subtle connecting polyline between predicted level means
    if (nCat >= 2) {
      const meanLine = catPts
        .map((p, i) => `${i === 0 ? 'M' : 'L'} ${xScale(i).toFixed(2)} ${yScale(p.predicted).toFixed(2)}`)
        .join(' ');
      dataG.appendChild(
        el('path', {
          d: meanLine,
          fill: 'none',
          stroke: theme.inkMuted,
          'stroke-width': 1.25,
          'stroke-dasharray': '4,3',
          opacity: 0.65,
          'data-pub-stroke': '#64748b',
        })
      );
    }

    const capW = clamp((pw / nCat) * 0.16, 6, 16);
    const hasLsd = catPts.some((p) => isFiniteNum(p.lsd_low) && isFiniteNum(p.lsd_high));

    catPts.forEach((p, idx) => {
      const cx = xScale(idx);
      const cy = yScale(p.predicted);

      // 95% CI Error bar (solid sapphire)
      if (isFiniteNum(p.ci_low) && isFiniteNum(p.ci_high)) {
        const yLo = yScale(p.ci_low);
        const yHi = yScale(p.ci_high);
        const ciX = hasLsd ? cx - 6 : cx;
        dataG.appendChild(
          el('line', { x1: ciX, y1: yHi, x2: ciX, y2: yLo, stroke: '#0284c7', 'stroke-width': 1.8 })
        );
        dataG.appendChild(
          el('line', { x1: ciX - capW * 0.55, y1: yHi, x2: ciX + capW * 0.55, y2: yHi, stroke: '#0284c7', 'stroke-width': 1.8 })
        );
        dataG.appendChild(
          el('line', { x1: ciX - capW * 0.55, y1: yLo, x2: ciX + capW * 0.55, y2: yLo, stroke: '#0284c7', 'stroke-width': 1.8 })
        );
      }

      // LSD Comparison I-bar (Design-Expert style amber/emerald bracket)
      if (isFiniteNum(p.lsd_low) && isFiniteNum(p.lsd_high)) {
        const yLo = yScale(p.lsd_low);
        const yHi = yScale(p.lsd_high);
        const lsdX = cx + 6;
        dataG.appendChild(
          el('line', { x1: lsdX, y1: yHi, x2: lsdX, y2: yLo, stroke: '#d97706', 'stroke-width': 2.2 })
        );
        dataG.appendChild(
          el('line', { x1: lsdX - capW * 0.65, y1: yHi, x2: lsdX + capW * 0.65, y2: yHi, stroke: '#d97706', 'stroke-width': 2.2 })
        );
        dataG.appendChild(
          el('line', { x1: lsdX - capW * 0.65, y1: yLo, x2: lsdX + capW * 0.65, y2: yLo, stroke: '#d97706', 'stroke-width': 2.2 })
        );
      }

      // Point estimate marker
      const pt = el('rect', {
        class: 'svg2d-interactive',
        x: cx - 5,
        y: cy - 5,
        width: 10,
        height: 10,
        rx: 2,
        fill: theme.ink,
        stroke: '#ffffff',
        'stroke-width': 1.5,
        'data-pub-fill': '#0f172a',
      });
      bindTooltip(
        pt,
        tooltipHtml(`${fName}: ${p.level} (n=${p.n_level ?? '?'})`, [
          ['Predicted Mean', formatNum(p.predicted, 4)],
          [`${confPct}% CI`, `[${formatNum(p.ci_low, 4)}, ${formatNum(p.ci_high, 4)}]`],
          hasLsd ? ['LSD Bar', `[${formatNum(p.lsd_low, 4)}, ${formatNum(p.lsd_high, 4)}]`] : null,
        ]),
        theme.name
      );
      dataG.appendChild(pt);
    });

    // Overlaid categoric design points (gently spread horizontally per level)
    const levelToIdx = new Map(catPts.map((p, i) => [p.level, i]));
    const countPerLvl = new Map();
    for (const dp of designPts) {
      const idx = levelToIdx.get(dp.level);
      const yVal = dp.y_actual ?? dp.yActual;
      if (idx === undefined || !isFiniteNum(yVal)) continue;
      const c = countPerLvl.get(idx) ?? 0;
      countPerLvl.set(idx, c + 1);
      const jitter = ((c % 5) - 2) * 4;
      const dot = el('circle', {
        class: 'svg2d-interactive',
        cx: xScale(idx) + jitter,
        cy: yScale(yVal),
        r: 3.8,
        fill: '#dc2626',
        opacity: 0.85,
        stroke: '#ffffff',
        'stroke-width': 1.1,
      });
      bindTooltip(
        dot,
        tooltipHtml(`Run Std #${dp.std_order ?? '?'} (${dp.level})`, [
          [`Actual ${rName}`, formatNum(yVal, 4)],
          ['Predicted', formatNum(dp.y_predicted, 4)],
        ]),
        theme.name
      );
      dataG.appendChild(dot);
    }

    svg.appendChild(dataG);

    // Compact legend for CI & LSD bars
    const lx = mLeft + pw - (hasLsd ? 215 : 118);
    const ly = mTop + 8;
    const legG = el('g');
    legG.appendChild(
      el('rect', { class: 'svg2d-legend-bg', x: lx, y: ly, width: hasLsd ? 208 : 110, height: 26, rx: 5 })
    );
    legG.appendChild(el('line', { x1: lx + 9, y1: ly + 13, x2: lx + 23, y2: ly + 13, stroke: '#0284c7', 'stroke-width': 2.2 }));
    legG.appendChild(el('text', { class: 'svg2d-legend-text', x: lx + 28, y: ly + 17 }, `${confPct}% CI`));
    if (hasLsd) {
      legG.appendChild(el('line', { x1: lx + 82, y1: ly + 13, x2: lx + 96, y2: ly + 13, stroke: '#d97706', 'stroke-width': 2.4 }));
      legG.appendChild(
        el(
          'text',
          { class: 'svg2d-legend-text', x: lx + 101, y: ly + 17 },
          isFiniteNum(lsdHalf) ? `LSD (±${formatNum(lsdHalf, 2)})` : 'LSD Bars'
        )
      );
    }
    svg.appendChild(legG);
  }

  return svg;
}

// ============================================================================
// 15. Renderer 9: Two-Factor Interaction Graph
// ============================================================================

function drawMarkerShape(parent, shapeIdx, cx, cy, r, fill, stroke, attrs = {}) {
  const s = shapeIdx % 4;
  if (s === 0) {
    return parent.appendChild(el('circle', { cx, cy, r, fill, stroke, 'stroke-width': 1.3, ...attrs }));
  }
  if (s === 1) {
    return parent.appendChild(
      el('rect', { x: cx - r, y: cy - r, width: r * 2, height: r * 2, rx: 1.2, fill, stroke, 'stroke-width': 1.3, ...attrs })
    );
  }
  if (s === 2) {
    const h = r * 1.25;
    const d = `M ${cx} ${cy - h} L ${cx + h} ${cy + h * 0.85} L ${cx - h} ${cy + h * 0.85} Z`;
    return parent.appendChild(el('path', { d, fill, stroke, 'stroke-width': 1.3, ...attrs }));
  }
  const h = r * 1.25;
  const d = `M ${cx} ${cy - h} L ${cx + h} ${cy} L ${cx} ${cy + h} L ${cx - h} ${cy} Z`;
  return parent.appendChild(el('path', { d, fill, stroke, 'stroke-width': 1.3, ...attrs }));
}

export function renderInteractionPlot(container, graph, options = {}) {
  const xIsCat = Boolean(graph?.x_is_categoric ?? graph?.xIsCategoric);
  const xNum = graph?.x_numeric ?? graph?.xNumeric ?? [];
  const xLabels = graph?.x_labels ?? graph?.xLabels ?? [];
  const series = graph?.series ?? [];
  const fxId = graph?.factor_x_id ?? graph?.factorXId ?? '';
  const fxName = graph?.factor_x_name ?? graph?.factorXName ?? 'Factor X';
  const fxUnits = graph?.factor_x_units ?? graph?.factorXUnits ?? '';
  const ftId = graph?.factor_trace_id ?? graph?.factorTraceId ?? '';
  const ftName = graph?.factor_trace_name ?? graph?.factorTraceName ?? 'Trace';
  const ftUnits = graph?.factor_trace_units ?? graph?.factorTraceUnits ?? '';
  const rName = graph?.response_name ?? graph?.responseName ?? 'Response';
  const rUnits = graph?.response_units ?? graph?.responseUnits ?? '';
  const alpha = isFiniteNum(graph?.alpha) ? graph.alpha : 0.05;
  const confPct = Math.round((1 - alpha) * 100);

  const xLabel = options.xLabel ?? formatAxisLabel(fxId, fxName, fxUnits);
  const yLabel = options.yLabel ?? formatAxisLabel('', rName, rUnits);
  const traceTitle = formatAxisLabel(ftId, ftName, ftUnits);
  const title = options.title ?? `Interaction: ${fxId || fxName} × ${ftId || ftName}`;
  const subtitle = options.subtitle ?? `${rName} with ${confPct}% Confidence Intervals`;

  if (series.length === 0 || (!xIsCat && xNum.length < 2) || (xIsCat && xLabels.length === 0)) {
    return drawEmptyState(container, 'No Interaction plot data available', { ...options, title });
  }

  const allY = [];
  for (const s of series) {
    for (const v of s.predicted ?? []) if (isFiniteNum(v)) allY.push(v);
    for (const v of s.ci_low ?? []) if (isFiniteNum(v)) allY.push(v);
    for (const v of s.ci_high ?? []) if (isFiniteNum(v)) allY.push(v);
  }
  if (allY.length === 0) {
    return drawEmptyState(container, 'Predicted interaction values are non-finite', { ...options, title });
  }

  const width = options.width ?? 680;
  const height = options.height ?? 420;
  const { svg, defs, theme } = createSvgRoot(container, width, height, { ...options, title });
  const headerBottom = drawTitleHeader(svg, width, title, subtitle);

  const yInfo = niceScale(Math.min(...allY), Math.max(...allY), 7, { pad: 0.08 });
  const mLeft = computeLeftMargin(yInfo.ticks.map((v) => formatTick(v, yInfo.step)), 64);
  const maxLegText = Math.max(
    estimateTextWidth(traceTitle, 10.5),
    ...series.map((s) => estimateTextWidth(s.trace_label ?? s.traceLabel ?? '', 10.5))
  );
  const legW = clamp(Math.round(maxLegText + 42), 116, 178);
  const mRight = legW + 24;
  const mTop = Math.max(headerBottom + 12, 48);
  const mBottom = xIsCat && xLabels.length > 5 ? 68 : 52;
  const pw = width - mLeft - mRight;
  const ph = height - mTop - mBottom;
  const yScale = (v) => mTop + ph - ((v - yInfo.min) / (yInfo.max - yInfo.min)) * ph;

  let xScale;
  if (xIsCat) {
    const nX = xLabels.length;
    xScale = (i) => mLeft + ((i + 0.5) / nX) * pw;
    drawCartesianFrame(svg, {
      x0: mLeft,
      y0: mTop,
      pw,
      ph,
      xScale,
      yScale,
      xTicks: xLabels.map((l, i) => ({ value: i, label: l })),
      yTicks: yInfo.ticks,
      yTickFormat: (v) => formatTick(v, yInfo.step),
      xLabel,
      yLabel,
      xGrid: false,
      xTickRotate: xLabels.length > 5 ? -28 : 0,
    });
  } else {
    const xInfo = niceScale(Math.min(...xNum), Math.max(...xNum), 7, { tight: true });
    xScale = (v) => mLeft + ((v - xInfo.min) / Math.max(1e-12, xInfo.max - xInfo.min)) * pw;
    drawCartesianFrame(svg, {
      x0: mLeft,
      y0: mTop,
      pw,
      ph,
      xScale,
      yScale,
      xTicks: xInfo.ticks,
      yTicks: yInfo.ticks,
      xTickFormat: (v) => formatTick(v, xInfo.step),
      yTickFormat: (v) => formatTick(v, yInfo.step),
      xLabel,
      yLabel,
    });
  }

  const clipId = addClipRect(defs, mLeft, mTop, pw, ph);
  const dataG = el('g', { 'clip-path': `url(#${clipId})` });

  series.forEach((s, sIdx) => {
    const col = SERIES_PALETTE[sIdx % SERIES_PALETTE.length];
    const dash = SERIES_DASHES[sIdx % SERIES_DASHES.length];
    const label = s.trace_label ?? s.traceLabel ?? `Series ${sIdx + 1}`;
    const preds = s.predicted ?? [];
    const ciLo = s.ci_low ?? [];
    const ciHi = s.ci_high ?? [];

    if (!xIsCat) {
      const pts = [];
      for (let i = 0; i < Math.min(xNum.length, preds.length); i++) {
        if (isFiniteNum(xNum[i]) && isFiniteNum(preds[i])) {
          pts.push({ x: xNum[i], y: preds[i], lo: ciLo[i], hi: ciHi[i] });
        }
      }
      if (pts.length === 0) return;

      // Translucent 95% CI ribbon
      const ciPts = pts.filter((p) => isFiniteNum(p.lo) && isFiniteNum(p.hi));
      if (ciPts.length >= 2) {
        const up = ciPts.map((p, i) => `${i === 0 ? 'M' : 'L'} ${xScale(p.x).toFixed(2)} ${yScale(p.hi).toFixed(2)}`);
        const dn = [...ciPts].reverse().map((p) => `L ${xScale(p.x).toFixed(2)} ${yScale(p.lo).toFixed(2)}`);
        dataG.appendChild(el('path', { d: `${up.join(' ')} ${dn.join(' ')} Z`, fill: col, opacity: 0.13 }));
      }

      const dLine = pts
        .map((p, i) => `${i === 0 ? 'M' : 'L'} ${xScale(p.x).toFixed(2)} ${yScale(p.y).toFixed(2)}`)
        .join(' ');
      dataG.appendChild(
        el('path', {
          d: dLine,
          fill: 'none',
          stroke: col,
          'stroke-width': 2.3,
          'stroke-dasharray': dash || null,
          'stroke-linejoin': 'round',
        })
      );

      // Markers at endpoints + midpoints for crisp readability & tooltips
      const stepIdx = Math.max(1, Math.floor((pts.length - 1) / 4));
      for (let i = 0; i < pts.length; i++) {
        if (i !== 0 && i !== pts.length - 1 && i % stepIdx !== 0) continue;
        const p = pts[i];
        const mEl = drawMarkerShape(dataG, sIdx, xScale(p.x), yScale(p.y), 4.2, col, '#ffffff', {
          class: 'svg2d-interactive',
        });
        bindTooltip(
          mEl,
          tooltipHtml(`${traceTitle}: ${label}`, [
            [fxName, `${formatNum(p.x, 4)}${fxUnits ? ' ' + fxUnits : ''}`],
            [`Predicted ${rName}`, formatNum(p.y, 4)],
            isFiniteNum(p.lo) && isFiniteNum(p.hi)
              ? [`${confPct}% CI`, `[${formatNum(p.lo, 4)}, ${formatNum(p.hi, 4)}]`]
              : null,
          ]),
          theme.name
        );
      }
    } else {
      // Categoric X with subtle horizontal dodge per series
      const dodgeStep = Math.min(10, (pw / Math.max(1, xLabels.length)) * 0.14);
      const dodge = (sIdx - (series.length - 1) / 2) * dodgeStep;
      const pts = [];
      for (let i = 0; i < Math.min(xLabels.length, preds.length); i++) {
        if (!isFiniteNum(preds[i])) continue;
        pts.push({ idx: i, lbl: xLabels[i], px: xScale(i) + dodge, y: preds[i], lo: ciLo[i], hi: ciHi[i] });
      }
      if (pts.length >= 2) {
        const dLine = pts.map((p, i) => `${i === 0 ? 'M' : 'L'} ${p.px.toFixed(2)} ${yScale(p.y).toFixed(2)}`).join(' ');
        dataG.appendChild(
          el('path', {
            d: dLine,
            fill: 'none',
            stroke: col,
            'stroke-width': 2.2,
            'stroke-dasharray': dash || null,
          })
        );
      }
      for (const p of pts) {
        if (isFiniteNum(p.lo) && isFiniteNum(p.hi)) {
          const yLo = yScale(p.lo);
          const yHi = yScale(p.hi);
          dataG.appendChild(el('line', { x1: p.px, y1: yHi, x2: p.px, y2: yLo, stroke: col, 'stroke-width': 1.5, opacity: 0.85 }));
          dataG.appendChild(el('line', { x1: p.px - 4, y1: yHi, x2: p.px + 4, y2: yHi, stroke: col, 'stroke-width': 1.5 }));
          dataG.appendChild(el('line', { x1: p.px - 4, y1: yLo, x2: p.px + 4, y2: yLo, stroke: col, 'stroke-width': 1.5 }));
        }
        const mEl = drawMarkerShape(dataG, sIdx, p.px, yScale(p.y), 4.6, col, '#ffffff', {
          class: 'svg2d-interactive',
        });
        bindTooltip(
          mEl,
          tooltipHtml(`${traceTitle}: ${label}`, [
            [fxName, p.lbl],
            [`Predicted ${rName}`, formatNum(p.y, 4)],
            isFiniteNum(p.lo) && isFiniteNum(p.hi)
              ? [`${confPct}% CI`, `[${formatNum(p.lo, 4)}, ${formatNum(p.hi, 4)}]`]
              : null,
          ]),
          theme.name
        );
      }
    }
  });

  svg.appendChild(dataG);

  // Clean right-side legend
  const legX = mLeft + pw + 12;
  const legY = mTop;
  const legH = 28 + series.length * 22 + 8;
  const legG = el('g');
  legG.appendChild(el('rect', { class: 'svg2d-legend-bg', x: legX, y: legY, width: legW, height: legH, rx: 7 }));
  legG.appendChild(
    el('text', { class: 'svg2d-badge-label', x: legX + 10, y: legY + 17 }, traceTitle.slice(0, 22))
  );
  series.forEach((s, sIdx) => {
    const col = SERIES_PALETTE[sIdx % SERIES_PALETTE.length];
    const dash = SERIES_DASHES[sIdx % SERIES_DASHES.length];
    const sy = legY + 34 + sIdx * 22;
    legG.appendChild(
      el('line', {
        x1: legX + 10,
        y1: sy,
        x2: legX + 30,
        y2: sy,
        stroke: col,
        'stroke-width': 2.2,
        'stroke-dasharray': dash || null,
      })
    );
    drawMarkerShape(legG, sIdx, legX + 20, sy, 3.6, col, '#ffffff');
    legG.appendChild(
      el(
        'text',
        { class: 'svg2d-legend-text', x: legX + 36, y: sy + 3.5 },
        String(s.trace_label ?? s.traceLabel ?? `S${sIdx + 1}`).slice(0, 18)
      )
    );
  });
  svg.appendChild(legG);

  return svg;
}

// ============================================================================
// 16. Renderer 10: Design-Expert Signature RSM Perturbation Plot
// ============================================================================

export function renderPerturbationPlot(container, graph, options = {}) {
  const curves = graph?.curves ?? [];
  const rName = graph?.response_name ?? graph?.responseName ?? 'Response';
  const rUnits = graph?.response_units ?? graph?.responseUnits ?? '';
  const refPred = graph?.ref_predicted ?? graph?.refPredicted;
  const title = options.title ?? `Perturbation — ${rName}`;
  const subtitle = options.subtitle ?? 'Response sensitivity across coded factor deviations from reference point (0.0)';

  if (curves.length === 0) {
    return drawEmptyState(container, 'No numeric factors available for Perturbation Plot', { ...options, title });
  }

  const allY = [];
  const allX = [];
  for (const c of curves) {
    const devs = c.deviations ?? c.coded_values ?? [];
    for (const x of devs) if (isFiniteNum(x)) allX.push(x);
    for (const y of c.predicted ?? []) if (isFiniteNum(y)) allY.push(y);
  }
  if (isFiniteNum(refPred)) allY.push(refPred);
  if (allY.length === 0) {
    return drawEmptyState(container, 'Perturbation predictions are non-finite', { ...options, title });
  }

  const width = options.width ?? 680;
  const height = options.height ?? 420;
  const { svg, defs, theme } = createSvgRoot(container, width, height, { ...options, title });
  const headerBottom = drawTitleHeader(svg, width, title, subtitle);

  const xMin = Math.min(-1, ...allX);
  const xMax = Math.max(1, ...allX);
  const xInfo = niceScale(xMin, xMax, 5, { tight: true });
  const yInfo = niceScale(Math.min(...allY), Math.max(...allY), 7, { pad: 0.09 });

  const mLeft = computeLeftMargin(yInfo.ticks.map((v) => formatTick(v, yInfo.step)), 64);
  const legW = 142;
  const mRight = legW + 26;
  const mTop = Math.max(headerBottom + 12, 48);
  const mBottom = 52;
  const pw = width - mLeft - mRight;
  const ph = height - mTop - mBottom;

  const xScale = (v) => mLeft + ((v - xInfo.min) / Math.max(1e-12, xInfo.max - xInfo.min)) * pw;
  const yScale = (v) => mTop + ph - ((v - yInfo.min) / (yInfo.max - yInfo.min)) * ph;

  drawCartesianFrame(svg, {
    x0: mLeft,
    y0: mTop,
    pw,
    ph,
    xScale,
    yScale,
    xTicks: [-1, -0.5, 0, 0.5, 1].filter((v) => v >= xInfo.min - 1e-6 && v <= xInfo.max + 1e-6),
    yTicks: yInfo.ticks,
    xTickFormat: (v) => (v > 0 ? `+${v.toFixed(1)}` : v.toFixed(1)),
    yTickFormat: (v) => formatTick(v, yInfo.step),
    xLabel: 'Deviation from Reference Point (Coded Units)',
    yLabel: formatAxisLabel('', rName, rUnits),
  });

  const clipId = addClipRect(defs, mLeft - 14, mTop, pw + 28, ph);
  const dataG = el('g', { 'clip-path': `url(#${clipId})` });

  // Reference point crosshair at (0, refPred)
  const cx0 = xScale(0);
  dataG.appendChild(
    el('line', {
      x1: cx0,
      y1: mTop,
      x2: cx0,
      y2: mTop + ph,
      stroke: theme.inkMuted,
      'stroke-width': 1.25,
      'stroke-dasharray': '5,3.5',
      opacity: 0.75,
      'data-pub-stroke': '#64748b',
    })
  );
  if (isFiniteNum(refPred)) {
    const cy0 = yScale(refPred);
    dataG.appendChild(
      el('line', {
        x1: mLeft,
        y1: cy0,
        x2: mLeft + pw,
        y2: cy0,
        stroke: theme.inkMuted,
        'stroke-width': 1.15,
        'stroke-dasharray': '4,4',
        opacity: 0.55,
        'data-pub-stroke': '#94a3b8',
      })
    );
  }

  const leftLabels = [];
  const rightLabels = [];

  curves.forEach((c, idx) => {
    const col = SERIES_PALETTE[idx % SERIES_PALETTE.length];
    const fId = c.factor_id ?? c.factorId ?? String.fromCharCode(65 + idx);
    const fName = c.factor_name ?? c.factorName ?? fId;
    const devs = c.deviations ?? c.coded_values ?? [];
    const actuals = c.actual_values ?? c.actualValues ?? [];
    const preds = c.predicted ?? [];

    const pts = [];
    for (let i = 0; i < Math.min(devs.length, preds.length); i++) {
      if (isFiniteNum(devs[i]) && isFiniteNum(preds[i])) {
        pts.push({ d: devs[i], actual: actuals[i], y: preds[i] });
      }
    }
    if (pts.length < 2) return;

    const pathD = pts.map((p, i) => `${i === 0 ? 'M' : 'L'} ${xScale(p.d).toFixed(2)} ${yScale(p.y).toFixed(2)}`).join(' ');
    const curvePath = el('path', {
      class: 'svg2d-interactive',
      d: pathD,
      fill: 'none',
      stroke: col,
      'stroke-width': 2.4,
      'stroke-linecap': 'round',
      'stroke-linejoin': 'round',
    });

    // Invisible wider hit stroke for effortless hover
    const hitPath = el('path', {
      'data-export-ignore': 'true',
      d: pathD,
      fill: 'none',
      stroke: 'transparent',
      'stroke-width': 12,
      style: 'cursor: pointer;',
    });
    const onCurveMove = (evt) => {
      const rect = svg.getBoundingClientRect();
      const sx = ((evt.clientX - rect.left) / rect.width) * width;
      const dVal = xInfo.min + clamp((sx - mLeft) / pw, 0, 1) * (xInfo.max - xInfo.min);
      let near = pts[0];
      let best = Infinity;
      for (const p of pts) {
        const dist = Math.abs(p.d - dVal);
        if (dist < best) {
          best = dist;
          near = p;
        }
      }
      showTooltip(
        evt,
        tooltipHtml(`${fId}: ${fName}`, [
          ['Coded Deviation', near.d > 0 ? `+${formatNum(near.d, 3)}` : formatNum(near.d, 3)],
          isFiniteNum(near.actual) ? ['Actual Setting', formatNum(near.actual, 4)] : null,
          [`Predicted ${rName}`, `${formatNum(near.y, 4)}${rUnits ? ' ' + rUnits : ''}`],
        ]),
        theme.name
      );
    };
    hitPath.addEventListener('pointermove', onCurveMove);
    hitPath.addEventListener('pointerleave', () => hideTooltip());

    dataG.appendChild(curvePath);
    dataG.appendChild(hitPath);

    const first = pts[0];
    const last = pts[pts.length - 1];
    leftLabels.push({ x: xScale(first.d) + 5, y: yScale(first.y), text: fId, col });
    rightLabels.push({ x: xScale(last.d) - 5, y: yScale(last.y), text: fId, col });
  });

  // Resolve vertical collisions for curve end-labels
  const nudgeLabels = (arr) => {
    arr.sort((a, b) => a.y - b.y);
    for (let i = 1; i < arr.length; i++) {
      if (arr[i].y - arr[i - 1].y < 13) {
        arr[i].y = arr[i - 1].y + 13;
      }
    }
    for (const item of arr) {
      item.y = clamp(item.y, mTop + 12, mTop + ph - 4);
    }
  };
  nudgeLabels(leftLabels);
  nudgeLabels(rightLabels);

  for (const l of leftLabels) {
    dataG.appendChild(
      el(
        'text',
        { class: 'svg2d-halo', x: l.x, y: l.y + 3.5, 'text-anchor': 'start', fill: l.col, 'font-size': 11, 'font-weight': 700 },
        l.text
      )
    );
  }
  for (const r of rightLabels) {
    dataG.appendChild(
      el(
        'text',
        { class: 'svg2d-halo', x: r.x, y: r.y + 3.5, 'text-anchor': 'end', fill: r.col, 'font-size': 11, 'font-weight': 700 },
        r.text
      )
    );
  }

  // Highlight reference center marker
  if (isFiniteNum(refPred)) {
    const refDot = el('circle', {
      class: 'svg2d-interactive',
      cx: cx0,
      cy: yScale(refPred),
      r: 5.2,
      fill: '#ffffff',
      stroke: theme.ink,
      'stroke-width': 2.2,
      'data-pub-stroke': '#0f172a',
    });
    bindTooltip(
      refDot,
      tooltipHtml('Reference Point (Center)', [
        ['Deviation', '0.000'],
        [`Predicted ${rName}`, `${formatNum(refPred, 4)}${rUnits ? ' ' + rUnits : ''}`],
      ]),
      theme.name
    );
    dataG.appendChild(refDot);
  }

  svg.appendChild(dataG);

  // Right-side Factor Legend
  const legX = mLeft + pw + 14;
  const legY = mTop;
  const legH = 26 + curves.length * 20 + 8;
  const legG = el('g');
  legG.appendChild(el('rect', { class: 'svg2d-legend-bg', x: legX, y: legY, width: legW, height: legH, rx: 7 }));
  legG.appendChild(el('text', { class: 'svg2d-badge-label', x: legX + 10, y: legY + 16 }, 'Factors'));
  curves.forEach((c, idx) => {
    const col = SERIES_PALETTE[idx % SERIES_PALETTE.length];
    const fId = c.factor_id ?? c.factorId ?? String.fromCharCode(65 + idx);
    const fName = c.factor_name ?? c.factorName ?? fId;
    const sy = legY + 32 + idx * 20;
    legG.appendChild(el('line', { x1: legX + 10, y1: sy, x2: legX + 26, y2: sy, stroke: col, 'stroke-width': 2.5 }));
    legG.appendChild(
      el('text', { class: 'svg2d-legend-text', x: legX + 32, y: sy + 3.5 }, `${fId}: ${fName}`.slice(0, 17))
    );
  });
  svg.appendChild(legG);

  return svg;
}

// ============================================================================
// 17. Renderer 11: Isometric 3D Projection Cube Plot (8 Corners)
// ============================================================================

export function renderCubePlot(container, cube, options = {}) {
  const corners = cube?.corners ?? [];
  const fIds = cube?.factor_ids ?? cube?.factorIds ?? ['A', 'B', 'C'];
  const fNames = cube?.factor_names ?? cube?.factorNames ?? fIds;
  const rName = cube?.response_name ?? cube?.responseName ?? 'Response';
  const rUnits = cube?.response_units ?? cube?.responseUnits ?? '';
  const title = options.title ?? `Cube Plot — ${rName}`;
  const subtitle = options.subtitle ?? `Predicted ${rName}${rUnits ? ` (${rUnits})` : ''} at 8 Factorial Corners`;

  if (corners.length < 8) {
    return drawEmptyState(container, 'Cube Plot requires 3 factors (8 corners)', { ...options, title });
  }

  const width = options.width ?? 620;
  const height = options.height ?? 440;
  const { svg, theme } = createSvgRoot(container, width, height, { ...options, title });
  drawTitleHeader(svg, width, title, subtitle);

  // Oblique isometric-style projection:
  // A (x): horizontal left->right, B (y): vertical bottom->top, C (z): diagonal back-right-up
  const size = 180;
  const dzX = 86;
  const dzY = -66;
  const originX = Math.round((width - size - dzX) / 2) + 8;
  const originY = Math.round(height / 2 + size / 2 + 24);

  const project = (cx, cy, cz) => {
    const ux = cx > 0 ? 1 : 0;
    const uy = cy > 0 ? 1 : 0;
    const uz = cz > 0 ? 1 : 0;
    return [originX + ux * size + uz * dzX, originY - uy * size + uz * dzY];
  };

  // Map corners by key "cx,cy,cz"
  const cornerMap = new Map();
  const preds = [];
  for (const c of corners) {
    const [cx, cy, cz] = c.coded ?? [-1, -1, -1];
    const key = `${cx > 0 ? 1 : -1},${cy > 0 ? 1 : -1},${cz > 0 ? 1 : -1}`;
    cornerMap.set(key, c);
    if (isFiniteNum(c.predicted)) preds.push(c.predicted);
  }
  const pMin = preds.length ? Math.min(...preds) : 0;
  const pMax = preds.length ? Math.max(...preds) : 1;
  const pSpan = Math.max(1e-12, pMax - pMin);

  const pt = (a, b, c) => project(a, b, c);

  // Subtle translucent cube faces (depth perception)
  const polyPts = (arr) => arr.map(([x, y]) => `${x.toFixed(1)},${y.toFixed(1)}`).join(' ');
  const faces = [
    { pts: [pt(-1, -1, 1), pt(1, -1, 1), pt(1, 1, 1), pt(-1, 1, 1)], op: 0.05 }, // back
    { pts: [pt(-1, -1, -1), pt(1, -1, -1), pt(1, -1, 1), pt(-1, -1, 1)], op: 0.09 }, // bottom
    { pts: [pt(1, -1, -1), pt(1, 1, -1), pt(1, 1, 1), pt(1, -1, 1)], op: 0.07 }, // right
    { pts: [pt(-1, 1, -1), pt(1, 1, -1), pt(1, 1, 1), pt(-1, 1, 1)], op: 0.06 }, // top
  ];
  for (const f of faces) {
    svg.appendChild(
      el('polygon', {
        points: polyPts(f.pts),
        fill: theme.accent,
        opacity: f.op,
        'data-pub-fill': '#0284c7',
      })
    );
  }

  // Hidden back edges (dashed) connected to (-1, -1, +1)
  const hiddenEdges = [
    [pt(-1, -1, 1), pt(1, -1, 1)],
    [pt(-1, -1, 1), pt(-1, 1, 1)],
    [pt(-1, -1, 1), pt(-1, -1, -1)],
  ];
  for (const [[x1, y1], [x2, y2]] of hiddenEdges) {
    svg.appendChild(
      el('line', {
        x1,
        y1,
        x2,
        y2,
        stroke: theme.inkMuted,
        'stroke-width': 1.3,
        'stroke-dasharray': '5,4',
        opacity: 0.7,
        'data-pub-stroke': '#94a3b8',
      })
    );
  }

  // Visible front/outer edges (solid crisp)
  const visibleEdges = [
    // Front face (z = -1)
    [pt(-1, -1, -1), pt(1, -1, -1)],
    [pt(1, -1, -1), pt(1, 1, -1)],
    [pt(1, 1, -1), pt(-1, 1, -1)],
    [pt(-1, 1, -1), pt(-1, -1, -1)],
    // Back outer edges (z = +1)
    [pt(-1, 1, 1), pt(1, 1, 1)],
    [pt(1, 1, 1), pt(1, -1, 1)],
    // Depth connectors
    [pt(1, -1, -1), pt(1, -1, 1)],
    [pt(1, 1, -1), pt(1, 1, 1)],
    [pt(-1, 1, -1), pt(-1, 1, 1)],
  ];
  for (const [[x1, y1], [x2, y2]] of visibleEdges) {
    svg.appendChild(
      el('line', {
        class: 'svg2d-axis-line',
        x1,
        y1,
        x2,
        y2,
        'stroke-width': 1.85,
      })
    );
  }

  // Extract low/high factor value labels from corners
  const cLow = cornerMap.get('-1,-1,-1');
  const cHigh = cornerMap.get('1,1,1');
  const fmtVal = (v) => {
    const raw = unwrapFactorValue(v);
    return typeof raw === 'number' ? formatNum(raw, 2) : String(raw);
  };
  const aLo = cLow ? fmtVal(cLow.factor_values?.[0]) : '−';
  const aHi = cHigh ? fmtVal(cHigh.factor_values?.[0]) : '+';
  const bLo = cLow ? fmtVal(cLow.factor_values?.[1]) : '−';
  const bHi = cHigh ? fmtVal(cHigh.factor_values?.[1]) : '+';
  const cLo = cLow ? fmtVal(cLow.factor_values?.[2]) : '−';
  const cHi = cHigh ? fmtVal(cHigh.factor_values?.[2]) : '+';

  // Axis labels along A (bottom), B (left), C (bottom-right depth)
  const [ax0, ay0] = pt(-1, -1, -1);
  const [ax1, ay1] = pt(1, -1, -1);
  const [bx1, by1] = pt(-1, 1, -1);
  const [cx1, cy1] = pt(1, -1, 1);

  // Factor A (bottom)
  svg.appendChild(
    el('text', { class: 'svg2d-axis-label', x: (ax0 + ax1) / 2, y: ay0 + 46, 'text-anchor': 'middle' }, `${fIds[0]}: ${fNames[0]}`)
  );
  svg.appendChild(el('text', { class: 'svg2d-tick-label', x: ax0, y: ay0 + 28, 'text-anchor': 'middle' }, `${fIds[0]}− (${aLo})`));
  svg.appendChild(el('text', { class: 'svg2d-tick-label', x: ax1, y: ay1 + 28, 'text-anchor': 'middle' }, `${fIds[0]}+ (${aHi})`));

  // Factor B (left)
  svg.appendChild(
    el(
      'text',
      {
        class: 'svg2d-axis-label',
        x: ax0 - 76,
        y: (ay0 + by1) / 2,
        'text-anchor': 'middle',
        transform: `rotate(-90, ${ax0 - 76}, ${(ay0 + by1) / 2})`,
      },
      `${fIds[1]}: ${fNames[1]}`
    )
  );
  svg.appendChild(el('text', { class: 'svg2d-tick-label', x: ax0 - 14, y: ay0 + 4, 'text-anchor': 'end' }, `${fIds[1]}− (${bLo})`));
  svg.appendChild(el('text', { class: 'svg2d-tick-label', x: bx1 - 14, y: by1 + 4, 'text-anchor': 'end' }, `${fIds[1]}+ (${bHi})`));

  // Factor C (depth)
  svg.appendChild(
    el(
      'text',
      {
        class: 'svg2d-axis-label',
        x: (ax1 + cx1) / 2 + 44,
        y: (ay1 + cy1) / 2 + 24,
        'text-anchor': 'start',
      },
      `${fIds[2]}: ${fNames[2]}`
    )
  );
  svg.appendChild(el('text', { class: 'svg2d-tick-label', x: cx1 + 14, y: cy1 + 18, 'text-anchor': 'start' }, `${fIds[2]}+ (${cHi})`));
  svg.appendChild(el('text', { class: 'svg2d-tick-label', x: ax1 + 14, y: ay1 + 14, 'text-anchor': 'start' }, `${fIds[2]}− (${cLo})`));

  // Draw all 8 corners with radially offset value badges (back corners first, front corners on top)
  const badgeOffsets = {
    '-1,-1,1': [-36, -16],
    '1,-1,1': [44, -8],
    '-1,1,1': [-42, -22],
    '1,1,1': [44, -20],
    '-1,-1,-1': [-44, 16],
    '1,-1,-1': [38, 16],
    '-1,1,-1': [-46, -18],
    '1,1,-1': [42, -16],
  };

  const renderOrder = [
    [-1, -1, 1],
    [1, -1, 1],
    [-1, 1, 1],
    [1, 1, 1],
    [-1, -1, -1],
    [1, -1, -1],
    [-1, 1, -1],
    [1, 1, -1],
  ];

  for (const [cx, cy, cz] of renderOrder) {
    const key = `${cx},${cy},${cz}`;
    const c = cornerMap.get(key);
    if (!c) continue;
    const [px, py] = project(cx, cy, cz);
    const val = c.predicted;
    const tNorm = isFiniteNum(val) ? (val - pMin) / pSpan : 0.5;
    const nodeCol = getColormapColor(0.08 + 0.84 * tNorm, 'design-expert');

    const [ox, oy] = badgeOffsets[key] ?? [24, -14];
    const bx = px + ox;
    const by = py + oy;
    const valText = formatNum(val, 3);
    const bw = Math.max(54, estimateTextWidth(valText, 11) + 16);
    const bh = 22;

    const gCorner = el('g', { class: 'svg2d-interactive' });
    gCorner.appendChild(
      el('line', {
        x1: px,
        y1: py,
        x2: bx,
        y2: by,
        stroke: nodeCol,
        'stroke-width': 1.25,
        opacity: 0.85,
      })
    );
    gCorner.appendChild(
      el('circle', {
        cx: px,
        cy: py,
        r: cz < 0 ? 6 : 5.2,
        fill: nodeCol,
        stroke: '#ffffff',
        'stroke-width': 1.8,
      })
    );
    gCorner.appendChild(
      el('rect', {
        class: 'svg2d-badge-bg',
        x: bx - bw / 2,
        y: by - bh / 2,
        width: bw,
        height: bh,
        rx: 6,
        stroke: nodeCol,
        'stroke-width': 1.4,
      })
    );
    gCorner.appendChild(
      el(
        'text',
        {
          class: 'svg2d-badge-value',
          x: bx,
          y: by + 4,
          'text-anchor': 'middle',
        },
        valText
      )
    );

    const fv = c.factor_values ?? [];
    bindTooltip(
      gCorner,
      tooltipHtml(`Corner (${cx > 0 ? '+' : '−'}, ${cy > 0 ? '+' : '−'}, ${cz > 0 ? '+' : '−'})`, [
        [`${fIds[0]}: ${fNames[0]}`, fmtVal(fv[0])],
        [`${fIds[1]}: ${fNames[1]}`, fmtVal(fv[1])],
        [`${fIds[2]}: ${fNames[2]}`, fmtVal(fv[2])],
        [`Predicted ${rName}`, `${formatNum(val, 4)}${rUnits ? ' ' + rUnits : ''}`],
      ]),
      theme.name
    );
    svg.appendChild(gCorner);
  }

  return svg;
}

// ============================================================================
// 18. Renderer 12: True Marching Squares 2D Contour Plot + Prediction Flags
// ============================================================================

function drawPredictionFlag(parent, { px, py, plotLeft, plotTop, plotW, plotH, lines, accent = '#0f172a', onRemove }) {
  const g = el('g', { class: 'svg2d-flag' });

  // Pin crosshair
  g.appendChild(el('circle', { cx: px, cy: py, r: 4.5, fill: '#ffffff', stroke: accent, 'stroke-width': 2 }));
  g.appendChild(el('circle', { cx: px, cy: py, r: 1.6, fill: accent }));

  const maxLineW = lines.reduce((m, s) => Math.max(m, estimateTextWidth(s, 10)), 64);
  const bw = Math.round(maxLineW + 18);
  const bh = Math.round(10 + lines.length * 14);

  // Position callout box cleanly inside plot bounds
  const preferRight = px + bw + 22 <= plotLeft + plotW;
  const preferUp = py - bh - 16 >= plotTop;
  const bx = preferRight ? px + 14 : Math.max(plotLeft + 4, px - bw - 14);
  const by = preferUp ? py - bh - 12 : Math.min(plotTop + plotH - bh - 4, py + 12);

  // Leader stem
  const stemX = preferRight ? bx : bx + bw;
  const stemY = by + bh / 2;
  g.appendChild(el('line', { x1: px, y1: py, x2: stemX, y2: stemY, stroke: accent, 'stroke-width': 1.25 }));

  g.appendChild(
    el('rect', {
      x: bx,
      y: by,
      width: bw,
      height: bh,
      rx: 5,
      fill: '#ffffff',
      stroke: accent,
      'stroke-width': 1.35,
      opacity: 0.96,
      style: onRemove ? 'cursor: pointer;' : null,
    })
  );

  lines.forEach((txt, idx) => {
    g.appendChild(
      el(
        'text',
        {
          x: bx + 8,
          y: by + 15 + idx * 14,
          fill: idx === lines.length - 1 ? accent : '#0f172a',
          'font-size': 10,
          'font-weight': idx === lines.length - 1 ? 700 : 600,
          'font-variant-numeric': 'tabular-nums',
          'pointer-events': 'none',
        },
        txt
      )
    );
  });

  if (typeof onRemove === 'function') {
    g.addEventListener('click', (evt) => {
      evt.stopPropagation();
      onRemove();
    });
  }
  parent.appendChild(g);
  return g;
}

export function renderContourPlot(container, data, options = {}) {
  const xValues = data?.xValues ?? data?.x_values ?? [];
  const yValues = data?.yValues ?? data?.y_values ?? [];
  const zGrid = data?.zGrid ?? data?.z_grid ?? data?.d_grid ?? data?.se_grid ?? [];

  const isDesirability = Boolean(!data?.zGrid && !data?.z_grid && data?.d_grid);
  const isSeGrid = Boolean(!data?.zGrid && !data?.z_grid && !data?.d_grid && data?.se_grid);

  const xLabel =
    data?.xLabel ??
    options.xLabel ??
    formatAxisLabel(data?.factor_x_id, data?.factor_x_name || 'Factor X', data?.factor_x_units);
  const yLabel =
    data?.yLabel ??
    options.yLabel ??
    formatAxisLabel(data?.factor_y_id, data?.factor_y_name || 'Factor Y', data?.factor_y_units);
  const zLabel =
    data?.zLabel ??
    options.zLabel ??
    (isDesirability
      ? 'Desirability'
      : isSeGrid
        ? 'Relative SE'
        : formatAxisLabel('', data?.response_name || 'Response', data?.response_units));

  const title = data?.title ?? options.title ?? `Contour Plot: ${zLabel}`;
  const subtitle = data?.subtitle ?? options.subtitle ?? 'Click anywhere on contour to drop a prediction flag';
  const colormap = data?.colormap ?? options.colormap ?? 'design-expert';
  const designPoints = data?.designPoints ?? data?.design_points ?? [];
  const initialFlags = data?.flags ?? options.flags ?? [];
  const onClickPoint = options.onClickPoint ?? data?.onClickPoint ?? null;

  const nx = xValues.length;
  const ny = yValues.length;
  if (nx < 2 || ny < 2 || zGrid.length < 2) {
    return drawEmptyState(container, 'Insufficient 2D grid data for Contour Plot', { ...options, title });
  }

  let zMin = Infinity;
  let zMax = -Infinity;
  for (let iy = 0; iy < ny; iy++) {
    for (let ix = 0; ix < nx; ix++) {
      const v = zGrid[iy]?.[ix];
      if (isFiniteNum(v)) {
        if (v < zMin) zMin = v;
        if (v > zMax) zMax = v;
      }
    }
  }
  if (!isFiniteNum(zMin) || !isFiniteNum(zMax)) {
    return drawEmptyState(container, 'Contour grid contains no finite values', { ...options, title });
  }
  if (Math.abs(zMax - zMin) < 1e-12) {
    zMin -= 0.5;
    zMax += 0.5;
  }

  const width = options.width ?? 660;
  const height = options.height ?? 470;
  const { svg, defs, theme } = createSvgRoot(container, width, height, { ...options, title });
  const headerBottom = drawTitleHeader(svg, width, title, subtitle);

  const xMin = Math.min(xValues[0], xValues[nx - 1]);
  const xMax = Math.max(xValues[0], xValues[nx - 1]);
  const yMin = Math.min(yValues[0], yValues[ny - 1]);
  const yMax = Math.max(yValues[0], yValues[ny - 1]);

  const xInfo = niceScale(xMin, xMax, 6, { tight: true });
  const yInfo = niceScale(yMin, yMax, 6, { tight: true });

  const mLeft = computeLeftMargin(yInfo.ticks.map((v) => formatTick(v, yInfo.step)), 64);
  const mRight = 92; // Colorbar + ticks
  const mTop = Math.max(headerBottom + 14, 52);
  const mBottom = 52;
  const pw = width - mLeft - mRight;
  const ph = height - mTop - mBottom;

  const xScale = (v) => mLeft + ((v - xMin) / Math.max(1e-12, xMax - xMin)) * pw;
  const yScale = (v) => mTop + ph - ((v - yMin) / Math.max(1e-12, yMax - yMin)) * ph;

  // Draw outer Cartesian frame (gridlines off behind filled contour)
  drawCartesianFrame(svg, {
    x0: mLeft,
    y0: mTop,
    pw,
    ph,
    xScale,
    yScale,
    xTicks: xInfo.ticks,
    yTicks: yInfo.ticks,
    xTickFormat: (v) => formatTick(v, xInfo.step),
    yTickFormat: (v) => formatTick(v, yInfo.step),
    xLabel,
    yLabel,
    xGrid: false,
    yGrid: false,
  });

  const clipId = addClipRect(defs, mLeft, mTop, pw, ph);
  const plotG = el('g', { 'clip-path': `url(#${clipId})` });

  // 1. Smooth color-filled grid cells (4-corner cell average, seamless overlap)
  const cellsG = el('g', { 'shape-rendering': 'crispEdges' });
  const zSpan = zMax - zMin;
  for (let iy = 0; iy < ny - 1; iy++) {
    const py1 = yScale(yValues[iy + 1]);
    const py0 = yScale(yValues[iy]);
    const ry = Math.min(py0, py1);
    const rh = Math.abs(py0 - py1) + 0.6;

    for (let ix = 0; ix < nx - 1; ix++) {
      const v00 = zGrid[iy]?.[ix];
      const v10 = zGrid[iy]?.[ix + 1];
      const v01 = zGrid[iy + 1]?.[ix];
      const v11 = zGrid[iy + 1]?.[ix + 1];
      if (!isFiniteNum(v00) || !isFiniteNum(v10) || !isFiniteNum(v01) || !isFiniteNum(v11)) continue;
      const vAvg = 0.25 * (v00 + v10 + v01 + v11);
      const px0 = xScale(xValues[ix]);
      const px1 = xScale(xValues[ix + 1]);
      const rx = Math.min(px0, px1);
      const rw = Math.abs(px1 - px0) + 0.6;

      cellsG.appendChild(
        el('rect', {
          x: rx.toFixed(2),
          y: ry.toFixed(2),
          width: rw.toFixed(2),
          height: rh.toFixed(2),
          fill: getColormapColor((vAvg - zMin) / zSpan, colormap),
        })
      );
    }
  }
  plotG.appendChild(cellsG);

  // 2. True Marching Squares isolines (8-12 nice-rounded levels) + inline white-haloed labels
  const levelCount = options.levels ?? 10;
  const levelScale = niceScale(zMin, zMax, clamp(levelCount, 6, 14), { tight: true });
  const levels = levelScale.ticks.filter((lv) => lv > zMin + zSpan * 0.015 && lv < zMax - zSpan * 0.015);

  const isoG = el('g', { class: 'svg2d-isolines' });
  const lblG = el('g', { class: 'svg2d-isoline-labels' });
  const placedBoxes = [];

  for (const lv of levels) {
    const polylines = marchingSquares(xValues, yValues, zGrid, lv);
    const lvText = formatTick(lv, levelScale.step);
    const estW = estimateTextWidth(lvText, 10) + 8;

    for (const poly of polylines) {
      if (poly.length < 2) continue;
      const pxPts = poly.map(([x, y]) => [xScale(x), yScale(y)]);
      const dStr = pxPts.map(([px, py], i) => `${i === 0 ? 'M' : 'L'} ${px.toFixed(1)} ${py.toFixed(1)}`).join(' ');
      isoG.appendChild(
        el('path', {
          d: dStr,
          fill: 'none',
          stroke: '#0f172a',
          'stroke-width': 1.15,
          opacity: 0.72,
          'stroke-linejoin': 'round',
        })
      );

      // Try placing inline white-haloed label at 0.5, 0.32, or 0.68 along curve without overlapping
      for (const frac of [0.5, 0.32, 0.68]) {
        const pose = samplePolylineLabelPose(pxPts, frac);
        if (!pose || pose.totalLen < 42) continue;
        if (
          pose.x < mLeft + 24 ||
          pose.x > mLeft + pw - 24 ||
          pose.y < mTop + 14 ||
          pose.y > mTop + ph - 14
        ) {
          continue;
        }
        const box = {
          x1: pose.x - estW / 2 - 4,
          x2: pose.x + estW / 2 + 4,
          y1: pose.y - 9,
          y2: pose.y + 9,
        };
        const overlaps = placedBoxes.some(
          (b) => !(box.x2 < b.x1 || box.x1 > b.x2 || box.y2 < b.y1 || box.y1 > b.y2)
        );
        if (!overlaps) {
          placedBoxes.push(box);
          lblG.appendChild(
            el(
              'text',
              {
                class: 'svg2d-halo-white',
                x: pose.x.toFixed(1),
                y: (pose.y + 3.5).toFixed(1),
                'text-anchor': 'middle',
                fill: '#0f172a',
                'font-size': 10,
                'font-weight': 700,
                'font-variant-numeric': 'tabular-nums',
                transform: `rotate(${pose.angle.toFixed(1)}, ${pose.x.toFixed(1)}, ${pose.y.toFixed(1)})`,
                'pointer-events': 'none',
              },
              lvText
            )
          );
          break;
        }
      }
    }
  }
  plotG.appendChild(isoG);
  plotG.appendChild(lblG);

  // Highlight optimal point if DesirabilityGrid provides best_x, best_y
  if (isFiniteNum(data?.best_x) && isFiniteNum(data?.best_y)) {
    const bx = xScale(data.best_x);
    const by = yScale(data.best_y);
    const star = el('circle', {
      cx: bx,
      cy: by,
      r: 6,
      fill: '#ffffff',
      stroke: '#dc2626',
      'stroke-width': 2.2,
    });
    bindTooltip(
      star,
      tooltipHtml('Best Grid Point', [
        [xLabel, formatNum(data.best_x, 4)],
        [yLabel, formatNum(data.best_y, 4)],
        [zLabel, formatNum(data.d_max, 4)],
      ]),
      theme.name
    );
    plotG.appendChild(star);
  }

  // 3. Overlaid Design Points (with replicate grouping & count badge)
  const dpGroups = new Map();
  for (const dp of designPoints) {
    if (!isFiniteNum(dp.x) || !isFiniteNum(dp.y)) continue;
    const key = `${Math.round(dp.x * 1e4)},${Math.round(dp.y * 1e4)}`;
    let grp = dpGroups.get(key);
    if (!grp) {
      grp = { x: dp.x, y: dp.y, runs: [] };
      dpGroups.set(key, grp);
    }
    grp.runs.push(dp);
  }

  const dpG = el('g', { class: 'svg2d-design-points' });
  for (const grp of dpGroups.values()) {
    const cx = xScale(grp.x);
    const cy = yScale(grp.y);
    const count = grp.runs.length;
    const gPt = el('g', { class: 'svg2d-interactive' });
    gPt.appendChild(
      el('circle', {
        cx,
        cy,
        r: count > 1 ? 7.2 : 4.8,
        fill: '#991b1b',
        stroke: '#ffffff',
        'stroke-width': 1.6,
      })
    );
    if (count > 1) {
      gPt.appendChild(
        el(
          'text',
          {
            x: cx,
            y: cy + 3.2,
            'text-anchor': 'middle',
            fill: '#ffffff',
            'font-size': 9,
            'font-weight': 700,
            'pointer-events': 'none',
          },
          String(count)
        )
      );
    }
    const tipRows = [
      [xLabel, formatNum(grp.x, 4)],
      [yLabel, formatNum(grp.y, 4)],
      ...grp.runs.slice(0, 5).map((r) => [
        `Std #${r.std_order ?? r.stdOrder ?? '?'}`,
        `Actual=${formatNum(r.z_actual ?? r.zActual, 3)}`,
      ]),
    ];
    if (count > 5) tipRows.push(['More', `+${count - 5} replicates`]);
    bindTooltip(
      gPt,
      tooltipHtml(count > 1 ? `Design Point (${count} Replicates)` : 'Design Point', tipRows),
      theme.name
    );
    dpG.appendChild(gPt);
  }
  plotG.appendChild(dpG);

  // 4. Interactive Prediction Flags Layer
  const flagsLayer = el('g', { class: 'svg2d-flags-layer' });
  const activeFlags = initialFlags
    .filter((f) => isFiniteNum(f?.x) && isFiniteNum(f?.y))
    .map((f) => ({
      x: f.x,
      y: f.y,
      z: isFiniteNum(f.z) ? f.z : bilinearInterpolate(xValues, yValues, zGrid, f.x, f.y),
      label: f.label ?? '',
    }));

  const shortX = data?.factor_x_id || xLabel.split('(')[0].trim().slice(0, 12);
  const shortY = data?.factor_y_id || yLabel.split('(')[0].trim().slice(0, 12);
  const shortZ = (data?.response_name || zLabel.split('(')[0]).trim().slice(0, 14);

  const rerenderFlags = () => {
    flagsLayer.innerHTML = '';
    activeFlags.forEach((fl, idx) => {
      const lines = [
        `${shortX}: ${formatNum(fl.x, 3)}`,
        `${shortY}: ${formatNum(fl.y, 3)}`,
        `${shortZ}: ${formatNum(fl.z, 3)}`,
      ];
      if (fl.label) lines.unshift(fl.label);
      drawPredictionFlag(flagsLayer, {
        px: xScale(fl.x),
        py: yScale(fl.y),
        plotLeft: mLeft,
        plotTop: mTop,
        plotW: pw,
        plotH: ph,
        lines,
        accent: '#0f172a',
        onRemove: () => {
          activeFlags.splice(idx, 1);
          rerenderFlags();
        },
      });
    });
  };
  rerenderFlags();

  // Interactive cursor + click-to-flag hit layer
  const hitRect = el('rect', {
    'data-export-ignore': 'true',
    x: mLeft,
    y: mTop,
    width: pw,
    height: ph,
    fill: 'transparent',
    style: 'cursor: crosshair;',
  });

  const coordsFromEvent = (evt) => {
    const rect = svg.getBoundingClientRect();
    const sx = ((evt.clientX - rect.left) / rect.width) * width;
    const sy = ((evt.clientY - rect.top) / rect.height) * height;
    const fx = clamp((sx - mLeft) / pw, 0, 1);
    const fy = clamp(1 - (sy - mTop) / ph, 0, 1);
    const x = xMin + fx * (xMax - xMin);
    const y = yMin + fy * (yMax - yMin);
    const z = bilinearInterpolate(xValues, yValues, zGrid, x, y);
    return { x, y, z };
  };

  hitRect.addEventListener('pointermove', (evt) => {
    const { x, y, z } = coordsFromEvent(evt);
    showTooltip(
      evt,
      tooltipHtml('Surface Prediction (Click to Flag)', [
        [xLabel, formatNum(x, 4)],
        [yLabel, formatNum(y, 4)],
        [zLabel, formatNum(z, 4)],
      ]),
      theme.name
    );
  });
  hitRect.addEventListener('pointerleave', () => hideTooltip());
  hitRect.addEventListener('click', (evt) => {
    const { x, y, z } = coordsFromEvent(evt);
    if (!evt.shiftKey) activeFlags.length = 0;
    activeFlags.push({ x, y, z, label: '' });
    rerenderFlags();
    if (typeof onClickPoint === 'function') {
      onClickPoint(x, y, z);
    }
  });

  // Insert hitRect below design points & flags so those remain clickable
  plotG.insertBefore(hitRect, dpG);
  plotG.appendChild(flagsLayer);
  svg.appendChild(plotG);

  // Crisp border frame on top of contour fill
  svg.appendChild(
    el('rect', {
      x: mLeft,
      y: mTop,
      width: pw,
      height: ph,
      fill: 'none',
      stroke: theme.axis,
      'stroke-width': 1.25,
      'data-pub-stroke': '#334155',
    })
  );

  // 5. Right-side Colorbar Legend
  drawVerticalColorbar(svg, defs, {
    x: mLeft + pw + 16,
    y: mTop,
    width: 16,
    height: ph,
    min: zMin,
    max: zMax,
    colormap,
    label: shortZ,
  });

  return svg;
}

// ============================================================================
// 19. Renderer 13: Graphical Optimization (Overlay / Sweet Spot) Plot
// ============================================================================

export function renderOverlayPlot(container, overlay, options = {}) {
  const xValues = overlay?.x_values ?? overlay?.xValues ?? [];
  const yValues = overlay?.y_values ?? overlay?.yValues ?? [];
  const feasible = overlay?.feasible ?? [];
  const respGrids = overlay?.response_grids ?? overlay?.responseGrids ?? [];
  const respNames = overlay?.response_names ?? overlay?.responseNames ?? [];
  const respUnits = overlay?.response_units ?? overlay?.responseUnits ?? [];
  const respIndices = overlay?.response_indices ?? overlay?.responseIndices ?? respNames.map((_, i) => i);
  const feasibleFrac = overlay?.feasible_fraction ?? overlay?.feasibleFraction;
  const criteria = overlay?.criteria ?? options.criteria ?? [];
  const optimalPoint = overlay?.optimal_point ?? overlay?.optimalPoint ?? options.optimalPoint ?? options.bestPoint ?? null;
  const onClickPoint = options.onClickPoint ?? overlay?.onClickPoint ?? null;

  const xLabel =
    options.xLabel ??
    formatAxisLabel(overlay?.factor_x_id, overlay?.factor_x_name || 'Factor X', overlay?.factor_x_units);
  const yLabel =
    options.yLabel ??
    formatAxisLabel(overlay?.factor_y_id, overlay?.factor_y_name || 'Factor Y', overlay?.factor_y_units);
  const title = options.title ?? 'Overlay Plot — Graphical Optimization (Sweet Spot)';
  const pctStr = isFiniteNum(feasibleFrac) ? `${(feasibleFrac * 100).toFixed(1)}% Feasible Region` : 'Feasible Sweet Spot';
  const subtitle = options.subtitle ?? `${pctStr} • Click anywhere to inspect multi-response predictions`;

  const nx = xValues.length;
  const ny = yValues.length;
  if (nx < 2 || ny < 2 || feasible.length < 2) {
    return drawEmptyState(container, 'No Overlay Grid data available', { ...options, title });
  }

  const width = options.width ?? 700;
  const height = options.height ?? 475;
  const { svg, defs, theme } = createSvgRoot(container, width, height, { ...options, title });
  const headerBottom = drawTitleHeader(svg, width, title, subtitle);

  const xMin = Math.min(xValues[0], xValues[nx - 1]);
  const xMax = Math.max(xValues[0], xValues[nx - 1]);
  const yMin = Math.min(yValues[0], yValues[ny - 1]);
  const yMax = Math.max(yValues[0], yValues[ny - 1]);
  const xInfo = niceScale(xMin, xMax, 6, { tight: true });
  const yInfo = niceScale(yMin, yMax, 6, { tight: true });

  const mLeft = computeLeftMargin(yInfo.ticks.map((v) => formatTick(v, yInfo.step)), 64);
  const legW = 166;
  const mRight = legW + 24;
  const mTop = Math.max(headerBottom + 12, 50);
  const mBottom = 52;
  const pw = width - mLeft - mRight;
  const ph = height - mTop - mBottom;

  const xScale = (v) => mLeft + ((v - xMin) / Math.max(1e-12, xMax - xMin)) * pw;
  const yScale = (v) => mTop + ph - ((v - yMin) / Math.max(1e-12, yMax - yMin)) * ph;

  drawCartesianFrame(svg, {
    x0: mLeft,
    y0: mTop,
    pw,
    ph,
    xScale,
    yScale,
    xTicks: xInfo.ticks,
    yTicks: yInfo.ticks,
    xTickFormat: (v) => formatTick(v, xInfo.step),
    yTickFormat: (v) => formatTick(v, yInfo.step),
    xLabel,
    yLabel,
    xGrid: false,
    yGrid: false,
  });

  // Diagonal hatch pattern for infeasible cells
  const hatchId = uid('svg2d-infeasible-hatch');
  const pat = el('pattern', {
    id: hatchId,
    width: 8,
    height: 8,
    patternUnits: 'userSpaceOnUse',
    patternTransform: 'rotate(45)',
  });
  pat.appendChild(
    el('rect', {
      width: 8,
      height: 8,
      fill: theme.name === 'dark' ? 'rgba(100,116,139,0.45)' : '#cbd5e1',
      'data-pub-fill': '#cbd5e1',
    })
  );
  pat.appendChild(
    el('line', {
      x1: 0,
      y1: 0,
      x2: 0,
      y2: 8,
      stroke: theme.name === 'dark' ? 'rgba(148,163,184,0.35)' : '#94a3b8',
      'stroke-width': 1.5,
      'data-pub-stroke': '#94a3b8',
    })
  );
  defs.appendChild(pat);

  const clipId = addClipRect(defs, mLeft, mTop, pw, ph);
  const plotG = el('g', { 'clip-path': `url(#${clipId})` });

  // Fill entire plot background with infeasible hatched slate-gray
  plotG.appendChild(el('rect', { x: mLeft, y: mTop, width: pw, height: ph, fill: `url(#${hatchId})` }));

  // Paint glowing golden-yellow Sweet Spot cells where feasible
  const sweetG = el('g', { 'shape-rendering': 'crispEdges' });
  const dxStep = pw / (nx - 1);
  const dyStep = ph / (ny - 1);
  for (let iy = 0; iy < ny; iy++) {
    for (let ix = 0; ix < nx; ix++) {
      if (!feasible[iy]?.[ix]) continue;
      const cx = xScale(xValues[ix]);
      const cy = yScale(yValues[iy]);
      sweetG.appendChild(
        el('rect', {
          x: (cx - dxStep * 0.52).toFixed(2),
          y: (cy - dyStep * 0.52).toFixed(2),
          width: (dxStep * 1.04).toFixed(2),
          height: (dyStep * 1.04).toFixed(2),
          fill: '#fef08a',
        })
      );
    }
  }
  plotG.appendChild(sweetG);

  // Subtle Marching Squares outline around the Sweet Spot boolean field
  const feasNumGrid = feasible.map((row) => row.map((b) => (b ? 1 : 0)));
  const sweetOutline = marchingSquares(xValues, yValues, feasNumGrid, 0.5);
  for (const poly of sweetOutline) {
    if (poly.length < 2) continue;
    const dStr = poly.map(([x, y], i) => `${i === 0 ? 'M' : 'L'} ${xScale(x).toFixed(1)} ${yScale(y).toFixed(1)}`).join(' ');
    plotG.appendChild(
      el('path', {
        d: dStr,
        fill: 'none',
        stroke: '#ca8a04',
        'stroke-width': 1.6,
        opacity: 0.75,
        'stroke-linejoin': 'round',
      })
    );
  }

  // Boundary contour lines for every criterion's lower & upper limit via Marching Squares
  const boundaryPalette = ['#1d4ed8', '#dc2626', '#059669', '#7c3aed', '#ea580c', '#0891b2'];
  const placedBoxes = [];
  const legendConstraints = [];

  criteria.forEach((crit, cIdx) => {
    const rIdx = crit.response_index ?? crit.responseIndex ?? cIdx;
    let gridPos = respIndices.indexOf(rIdx);
    if (gridPos === -1) gridPos = cIdx;
    const grid = respGrids[gridPos];
    if (!grid) return;

    const rName = respNames[gridPos] ?? `R${rIdx + 1}`;
    const col = boundaryPalette[gridPos % boundaryPalette.length];

    const bounds = [];
    if (isFiniteNum(crit.lower)) bounds.push({ val: crit.lower, kind: 'lower', dashed: false });
    if (isFiniteNum(crit.upper)) bounds.push({ val: crit.upper, kind: 'upper', dashed: true });

    const descParts = [];
    if (isFiniteNum(crit.lower)) descParts.push(`≥ ${formatNum(crit.lower, 2)}`);
    if (isFiniteNum(crit.upper)) descParts.push(`≤ ${formatNum(crit.upper, 2)}`);
    if (descParts.length) {
      legendConstraints.push({ name: rName, desc: descParts.join(', '), col });
    }

    for (const bnd of bounds) {
      const polylines = marchingSquares(xValues, yValues, grid, bnd.val);
      const lbl = `${rName} = ${formatNum(bnd.val, 2)}`;
      const estW = estimateTextWidth(lbl, 9.8) + 8;

      for (const poly of polylines) {
        if (poly.length < 2) continue;
        const pxPts = poly.map(([x, y]) => [xScale(x), yScale(y)]);
        const dStr = pxPts.map(([px, py], i) => `${i === 0 ? 'M' : 'L'} ${px.toFixed(1)} ${py.toFixed(1)}`).join(' ');
        plotG.appendChild(
          el('path', {
            d: dStr,
            fill: 'none',
            stroke: col,
            'stroke-width': 2.0,
            'stroke-dasharray': bnd.dashed ? '6,3.5' : null,
            'stroke-linejoin': 'round',
          })
        );

        // Place white-haloed boundary contour label
        for (const frac of [0.5, 0.3, 0.7]) {
          const pose = samplePolylineLabelPose(pxPts, frac);
          if (!pose || pose.totalLen < 36) continue;
          if (
            pose.x < mLeft + 26 ||
            pose.x > mLeft + pw - 26 ||
            pose.y < mTop + 14 ||
            pose.y > mTop + ph - 14
          ) {
            continue;
          }
          const box = { x1: pose.x - estW / 2 - 3, x2: pose.x + estW / 2 + 3, y1: pose.y - 9, y2: pose.y + 9 };
          const overlaps = placedBoxes.some(
            (b) => !(box.x2 < b.x1 || box.x1 > b.x2 || box.y2 < b.y1 || box.y1 > b.y2)
          );
          if (!overlaps) {
            placedBoxes.push(box);
            plotG.appendChild(
              el(
                'text',
                {
                  class: 'svg2d-halo-white',
                  x: pose.x.toFixed(1),
                  y: (pose.y + 3.5).toFixed(1),
                  'text-anchor': 'middle',
                  fill: col,
                  'font-size': 9.8,
                  'font-weight': 700,
                  transform: `rotate(${pose.angle.toFixed(1)}, ${pose.x.toFixed(1)}, ${pose.y.toFixed(1)})`,
                  'pointer-events': 'none',
                },
                lbl
              )
            );
            break;
          }
        }
      }
    }
  });

  // Optional Optimal Solution Star Marker
  if (optimalPoint && isFiniteNum(optimalPoint.x) && isFiniteNum(optimalPoint.y)) {
    const ox = xScale(optimalPoint.x);
    const oy = yScale(optimalPoint.y);
    const starPts = [];
    for (let k = 0; k < 10; k++) {
      const ang = -Math.PI / 2 + (k * Math.PI) / 5;
      const rad = k % 2 === 0 ? 8.5 : 3.8;
      starPts.push(`${(ox + rad * Math.cos(ang)).toFixed(1)},${(oy + rad * Math.sin(ang)).toFixed(1)}`);
    }
    const star = el('polygon', {
      class: 'svg2d-interactive',
      points: starPts.join(' '),
      fill: '#dc2626',
      stroke: '#ffffff',
      'stroke-width': 1.5,
    });
    bindTooltip(
      star,
      tooltipHtml(optimalPoint.label || 'Optimal Solution', [
        [xLabel, formatNum(optimalPoint.x, 4)],
        [yLabel, formatNum(optimalPoint.y, 4)],
      ]),
      theme.name
    );
    plotG.appendChild(star);
  }

  // Interactive Clickable Multi-Response Flag
  const flagsLayer = el('g');
  const activeFlags = [];
  const shortX = overlay?.factor_x_id || xLabel.split('(')[0].trim().slice(0, 10);
  const shortY = overlay?.factor_y_id || yLabel.split('(')[0].trim().slice(0, 10);

  const inspectAt = (x, y) => {
    const values = respGrids.map((g, idx) => ({
      name: respNames[idx] ?? `R${idx + 1}`,
      units: respUnits[idx] ?? '',
      value: bilinearInterpolate(xValues, yValues, g, x, y),
    }));
    const ix = findBracketIndex(xValues, x);
    const iy = findBracketIndex(yValues, y);
    const isFeas = Boolean(feasible[iy]?.[ix]);
    return { values, isFeas };
  };

  const rerenderFlags = () => {
    flagsLayer.innerHTML = '';
    activeFlags.forEach((fl, idx) => {
      const lines = [
        `${shortX}: ${formatNum(fl.x, 3)}, ${shortY}: ${formatNum(fl.y, 3)}`,
        ...fl.values.slice(0, 4).map((v) => `${v.name}: ${formatNum(v.value, 3)}${v.units ? ' ' + v.units : ''}`),
        fl.isFeas ? 'Sweet Spot (Feasible)' : 'Infeasible',
      ];
      drawPredictionFlag(flagsLayer, {
        px: xScale(fl.x),
        py: yScale(fl.y),
        plotLeft: mLeft,
        plotTop: mTop,
        plotW: pw,
        plotH: ph,
        lines,
        accent: fl.isFeas ? '#059669' : '#dc2626',
        onRemove: () => {
          activeFlags.splice(idx, 1);
          rerenderFlags();
        },
      });
    });
  };

  const hitRect = el('rect', {
    'data-export-ignore': 'true',
    x: mLeft,
    y: mTop,
    width: pw,
    height: ph,
    fill: 'transparent',
    style: 'cursor: crosshair;',
  });
  const coordsFromEvt = (evt) => {
    const rect = svg.getBoundingClientRect();
    const sx = ((evt.clientX - rect.left) / rect.width) * width;
    const sy = ((evt.clientY - rect.top) / rect.height) * height;
    const x = xMin + clamp((sx - mLeft) / pw, 0, 1) * (xMax - xMin);
    const y = yMin + clamp(1 - (sy - mTop) / ph, 0, 1) * (yMax - yMin);
    return { x, y, ...inspectAt(x, y) };
  };
  hitRect.addEventListener('pointermove', (evt) => {
    const { x, y, values, isFeas } = coordsFromEvt(evt);
    showTooltip(
      evt,
      tooltipHtml(isFeas ? 'Sweet Spot (Feasible)' : 'Outside Criteria (Infeasible)', [
        [xLabel, formatNum(x, 4)],
        [yLabel, formatNum(y, 4)],
        ...values.map((v) => [v.name, `${formatNum(v.value, 3)}${v.units ? ' ' + v.units : ''}`]),
      ]),
      theme.name
    );
  });
  hitRect.addEventListener('pointerleave', () => hideTooltip());
  hitRect.addEventListener('click', (evt) => {
    const { x, y, values, isFeas } = coordsFromEvt(evt);
    if (!evt.shiftKey) activeFlags.length = 0;
    activeFlags.push({ x, y, values, isFeas });
    rerenderFlags();
    if (typeof onClickPoint === 'function') {
      onClickPoint(x, y, values, isFeas);
    }
  });

  plotG.appendChild(hitRect);
  plotG.appendChild(flagsLayer);
  svg.appendChild(plotG);

  // Outer frame border
  svg.appendChild(
    el('rect', {
      x: mLeft,
      y: mTop,
      width: pw,
      height: ph,
      fill: 'none',
      stroke: theme.axis,
      'stroke-width': 1.25,
      'data-pub-stroke': '#334155',
    })
  );

  // Right-side Legend
  const legX = mLeft + pw + 12;
  const legY = mTop;
  const legH = 74 + legendConstraints.length * 32 + 8;
  const legG = el('g');
  legG.appendChild(el('rect', { class: 'svg2d-legend-bg', x: legX, y: legY, width: legW, height: Math.min(ph, legH), rx: 7 }));
  legG.appendChild(el('text', { class: 'svg2d-badge-label', x: legX + 10, y: legY + 17 }, 'Feasibility'));

  // Sweet spot swatch
  legG.appendChild(el('rect', { x: legX + 10, y: legY + 25, width: 16, height: 12, rx: 2, fill: '#fef08a', stroke: '#ca8a04', 'stroke-width': 1 }));
  legG.appendChild(
    el('text', { class: 'svg2d-legend-text', x: legX + 32, y: legY + 35 }, isFiniteNum(feasibleFrac) ? `Sweet Spot (${(feasibleFrac * 100).toFixed(1)}%)` : 'Sweet Spot')
  );

  // Infeasible swatch
  legG.appendChild(el('rect', { x: legX + 10, y: legY + 45, width: 16, height: 12, rx: 2, fill: `url(#${hatchId})`, stroke: '#64748b', 'stroke-width': 0.9 }));
  legG.appendChild(el('text', { class: 'svg2d-legend-text', x: legX + 32, y: legY + 55 }, 'Infeasible'));

  legendConstraints.forEach((lc, i) => {
    const sy = legY + 78 + i * 32;
    if (sy + 14 > legY + ph) return;
    legG.appendChild(el('line', { x1: legX + 10, y1: sy, x2: legX + 26, y2: sy, stroke: lc.col, 'stroke-width': 2.2 }));
    legG.appendChild(el('text', { class: 'svg2d-legend-text', x: legX + 32, y: sy + 3.5, 'font-weight': 700 }, lc.name.slice(0, 17)));
    legG.appendChild(el('text', { class: 'svg2d-tick-label', x: legX + 32, y: sy + 16, 'font-size': 9.5 }, lc.desc.slice(0, 20)));
  });

  svg.appendChild(legG);
  return svg;
}

// ============================================================================
// 20. Renderer 14: Design-Expert Iconic Desirability Ramps View
// ============================================================================

function evalDerringerSuich(y, goalObj, lower, upper, s = 1, t = 1) {
  const { kind, target } = normalizeGoalKind(goalObj);
  const wLow = Math.max(1e-4, isFiniteNum(s) ? s : 1);
  const wHigh = Math.max(1e-4, isFiniteNum(t) ? t : 1);
  if (kind === 'None') return 1;
  if (kind === 'InRange') return y >= lower - 1e-12 && y <= upper + 1e-12 ? 1 : 0;
  if (kind === 'Maximize') {
    if (upper <= lower) return y >= upper ? 1 : 0;
    if (y <= lower) return 0;
    if (y >= upper) return 1;
    return Math.pow((y - lower) / (upper - lower), wLow);
  }
  if (kind === 'Minimize') {
    if (upper <= lower) return y <= lower ? 1 : 0;
    if (y <= lower) return 1;
    if (y >= upper) return 0;
    return Math.pow((upper - y) / (upper - lower), wHigh);
  }
  if (kind === 'Target') {
    const T = isFiniteNum(target) ? target : 0.5 * (lower + upper);
    if (y < lower || y > upper) return 0;
    if (y <= T) return T > lower ? Math.pow((y - lower) / (T - lower), wLow) : 1;
    return upper > T ? Math.pow((upper - y) / (upper - T), wHigh) : 1;
  }
  if (kind === 'EqualTo') {
    const V = isFiniteNum(target) ? target : lower;
    return Math.abs(y - V) <= Math.max(1e-6, Math.abs(upper - lower) * 0.02) ? 1 : 0;
  }
  return 1;
}

export function renderDesirabilityRamps(container, data, options = {}) {
  const solution = data?.solution ?? data;
  const factorGoals = data?.factorGoals ?? data?.factor_goals ?? [];
  const responseGoals = data?.responseGoals ?? data?.response_goals ?? [];
  const factors = data?.factors ?? [];
  const responses = data?.responses ?? [];
  const title = data?.title ?? options.title ?? 'Desirability Ramps — Numerical Optimization';

  const factorVals = solution?.factor_values ?? solution?.factorValues ?? [];
  const predResps = solution?.predicted_responses ?? solution?.predictedResponses ?? [];
  const indivList = solution?.individual_desirabilities ?? solution?.individualDesirabilities ?? [];
  const overallD = solution?.overall_desirability ?? solution?.overallDesirability;
  const rank = solution?.rank;

  // Build unified ramp items (Factors first in red, then Responses in blue)
  const items = [];

  const findIndiv = (isFactor, idx) =>
    indivList.find((d) => Boolean(d.is_factor ?? d.isFactor) === isFactor && (d.index ?? -1) === idx);

  const nFactors = Math.max(factors.length, factorGoals.length, factorVals.length);
  for (let i = 0; i < nFactors; i++) {
    const fDef = factors[i] ?? {};
    const fGoal = factorGoals.find((g) => (g.factor_index ?? g.factorIndex) === i) ?? factorGoals[i] ?? {};
    const indiv = findIndiv(true, i);
    const val = unwrapFactorValue(factorVals[i] ?? indiv?.value);
    const isCat =
      fDef.type === 'Categoric' ||
      Boolean(fDef.kind?.Categoric) ||
      Array.isArray(fDef.levels) ||
      typeof val === 'string';
    const levels = fDef.levels ?? fDef.kind?.Categoric?.levels ?? (typeof val === 'string' ? [val] : []);
    const low = isFiniteNum(fGoal.lower)
      ? fGoal.lower
      : isFiniteNum(fDef.low)
        ? fDef.low
        : isFiniteNum(fDef.kind?.Numeric?.low)
          ? fDef.kind.Numeric.low
          : isFiniteNum(val)
            ? val - 1
            : 0;
    const high = isFiniteNum(fGoal.upper)
      ? fGoal.upper
      : isFiniteNum(fDef.high)
        ? fDef.high
        : isFiniteNum(fDef.kind?.Numeric?.high)
          ? fDef.kind.Numeric.high
          : isFiniteNum(val)
            ? val + 1
            : 1;

    items.push({
      isFactor: true,
      isCategoric: isCat,
      levels,
      id: fDef.id ?? String.fromCharCode(65 + i),
      name: fDef.name ?? indiv?.name ?? `Factor ${i + 1}`,
      units: fDef.units ?? '',
      goal: fGoal.goal ?? indiv?.goal ?? 'InRange',
      lower: low,
      upper: high,
      wLow: fGoal.weight_low ?? fGoal.weightLow ?? 1,
      wHigh: fGoal.weight_high ?? fGoal.weightHigh ?? 1,
      importance: fGoal.importance ?? indiv?.importance ?? 3,
      value: val,
      desirability: isFiniteNum(indiv?.desirability)
        ? indiv.desirability
        : isCat
          ? 1
          : evalDerringerSuich(Number(val), fGoal.goal ?? 'InRange', low, high, fGoal.weight_low ?? 1, fGoal.weight_high ?? 1),
    });
  }

  const nResps = Math.max(responses.length, responseGoals.length, predResps.length);
  for (let j = 0; j < nResps; j++) {
    const rDef = responses[j] ?? {};
    const rGoal = responseGoals.find((g) => (g.response_index ?? g.responseIndex) === j) ?? responseGoals[j] ?? {};
    const indiv = findIndiv(false, j);
    const val = predResps[j] ?? indiv?.value;
    const low = isFiniteNum(rGoal.lower) ? rGoal.lower : isFiniteNum(val) ? val * 0.9 : 0;
    const high = isFiniteNum(rGoal.upper) ? rGoal.upper : isFiniteNum(val) ? val * 1.1 : 1;

    items.push({
      isFactor: false,
      isCategoric: false,
      id: rDef.id ?? `R${j + 1}`,
      name: rDef.name ?? indiv?.name ?? `Response ${j + 1}`,
      units: rDef.units ?? '',
      goal: rGoal.goal ?? indiv?.goal ?? 'InRange',
      lower: low,
      upper: high,
      wLow: rGoal.weight_low ?? rGoal.weightLow ?? 1,
      wHigh: rGoal.weight_high ?? rGoal.weightHigh ?? 1,
      importance: rGoal.importance ?? indiv?.importance ?? 3,
      value: val,
      desirability: isFiniteNum(indiv?.desirability)
        ? indiv.desirability
        : evalDerringerSuich(Number(val), rGoal.goal ?? 'InRange', low, high, rGoal.weight_low ?? 1, rGoal.weight_high ?? 1),
    });
  }

  if (items.length === 0) {
    return drawEmptyState(container, 'No optimization solution available for Desirability Ramps', { ...options, title });
  }

  const cols = items.length <= 2 ? items.length : items.length === 4 ? 2 : 3;
  const rows = Math.ceil(items.length / cols);
  const cardW = 224;
  const cardH = 128;
  const gapX = 14;
  const gapY = 14;
  const padX = 18;
  const headerH = 68;
  const padBottom = 18;

  const width = options.width ?? Math.max(540, padX * 2 + cols * cardW + (cols - 1) * gapX);
  const actualCardW = (width - padX * 2 - (cols - 1) * gapX) / cols;
  const height = options.height ?? headerH + rows * cardH + (rows - 1) * gapY + padBottom;

  const { svg, theme } = createSvgRoot(container, width, height, { ...options, title });
  drawTitleHeader(
    svg,
    width,
    title,
    rank ? `Solution #${rank} • Red: Optimal Factor Settings • Blue: Predicted Responses` : 'Red: Optimal Factor Settings • Blue: Predicted Responses'
  );

  // Prominent Combined Desirability D Badge in header top-right
  const dVal = isFiniteNum(overallD) ? clamp(overallD, 0, 1) : 0;
  const dCol = dVal >= 0.75 ? '#059669' : dVal >= 0.45 ? '#d97706' : '#dc2626';
  const badgeW = 232;
  const badgeX = width - padX - badgeW;
  const badgeY = 12;
  svg.appendChild(
    el('rect', {
      class: 'svg2d-badge-bg',
      x: badgeX,
      y: badgeY,
      width: badgeW,
      height: 44,
      rx: 8,
      stroke: dCol,
      'stroke-width': 1.5,
    })
  );
  svg.appendChild(
    el(
      'text',
      { class: 'svg2d-badge-label', x: badgeX + 12, y: badgeY + 20, 'font-size': 9.5 },
      'Desirability'
    )
  );
  svg.appendChild(
    el(
      'text',
      {
        x: badgeX + badgeW - 12,
        y: badgeY + 24,
        'text-anchor': 'end',
        fill: dCol,
        'font-size': 16,
        'font-weight': 800,
        'font-variant-numeric': 'tabular-nums',
        'data-pub-fill': dCol,
      },
      `D = ${dVal.toFixed(3)}`
    )
  );
  // Mini desirability progress gauge inside badge
  const barW = badgeW - 24;
  svg.appendChild(el('rect', { x: badgeX + 12, y: badgeY + 32, width: barW, height: 5, rx: 2.5, fill: '#e2e8f0' }));
  svg.appendChild(el('rect', { x: badgeX + 12, y: badgeY + 32, width: Math.max(2, barW * dVal), height: 5, rx: 2.5, fill: dCol }));

  // Render each mini ramp card
  items.forEach((item, idx) => {
    const c = idx % cols;
    const r = Math.floor(idx / cols);
    const cx = padX + c * (actualCardW + gapX);
    const cy = headerH + r * (cardH + gapY);

    const dotCol = item.isFactor ? '#dc2626' : '#2563eb';
    const tintFill = item.isFactor ? 'rgba(220,38,38,0.09)' : 'rgba(37,99,235,0.09)';
    const goalInfo = normalizeGoalKind(item.goal);
    const goalText =
      goalInfo.kind === 'Target' && isFiniteNum(goalInfo.target)
        ? `Target: ${formatNum(goalInfo.target, 2)}`
        : goalInfo.kind === 'EqualTo' && isFiniteNum(goalInfo.target)
          ? `Equal: ${formatNum(goalInfo.target, 2)}`
          : goalInfo.kind === 'InRange'
            ? 'In Range'
            : goalInfo.kind;

    const cardG = el('g', { class: 'svg2d-interactive' });
    cardG.appendChild(
      el('rect', { class: 'svg2d-plot-bg', x: cx, y: cy, width: actualCardW, height: cardH, rx: 8 })
    );

    // Card header: Name + d_i badge
    const headerTitle = `${item.id ? item.id + ': ' : ''}${item.name}`;
    cardG.appendChild(
      el(
        'text',
        {
          class: 'svg2d-axis-label',
          x: cx + 10,
          y: cy + 18,
          'font-size': 11,
        },
        headerTitle.slice(0, 22)
      )
    );
    cardG.appendChild(
      el(
        'text',
        {
          x: cx + actualCardW - 10,
          y: cy + 18,
          'text-anchor': 'end',
          fill: dotCol,
          'font-size': 10,
          'font-weight': 700,
          'font-variant-numeric': 'tabular-nums',
        },
        `d = ${formatNum(item.desirability, 3)}`
      )
    );
    cardG.appendChild(
      el('text', { class: 'svg2d-tick-label', x: cx + 10, y: cy + 31, 'font-size': 9.5 }, goalText)
    );

    if (item.isCategoric) {
      // Categoric factor level pills inside card
      const lvls = item.levels.length ? item.levels : [String(item.value)];
      const pillZoneY = cy + 48;
      const pillW = clamp((actualCardW - 20 - (lvls.length - 1) * 6) / lvls.length, 38, 90);
      lvls.slice(0, 4).forEach((lv, lIdx) => {
        const isSel = String(lv) === String(item.value);
        const px = cx + 10 + lIdx * (pillW + 6);
        cardG.appendChild(
          el('rect', {
            x: px,
            y: pillZoneY,
            width: pillW,
            height: 28,
            rx: 6,
            fill: isSel ? dotCol : theme.badgeBg,
            stroke: isSel ? dotCol : theme.border,
            'stroke-width': 1.2,
            'data-pub-fill': isSel ? dotCol : '#f8fafc',
          })
        );
        cardG.appendChild(
          el(
            'text',
            {
              x: px + pillW / 2,
              y: pillZoneY + 18,
              'text-anchor': 'middle',
              fill: isSel ? '#ffffff' : theme.inkSecondary,
              'font-size': 10.5,
              'font-weight': isSel ? 700 : 500,
              'data-pub-fill': isSel ? '#ffffff' : '#334155',
            },
            String(lv).slice(0, 10)
          )
        );
      });
      cardG.appendChild(
        el(
          'text',
          {
            x: cx + actualCardW / 2,
            y: cy + cardH - 12,
            'text-anchor': 'middle',
            fill: dotCol,
            'font-size': 11.5,
            'font-weight': 700,
          },
          `${item.name} = ${item.value}`
        )
      );
    } else {
      // Numeric Derringer-Suich ramp
      const rx0 = cx + 16;
      const ry0 = cy + 40;
      const rw = actualCardW - 32;
      const rh = 46;
      const rx1 = rx0 + rw;
      const ry1 = ry0 + rh;

      const lo = item.lower;
      const hi = item.upper;
      const numVal = Number(item.value);
      const rawSpan = Math.max(1e-9, Math.abs(hi - lo));
      const pad = rawSpan * 0.14;
      const domMin = Math.min(lo, isFiniteNum(numVal) ? numVal : lo) - pad;
      const domMax = Math.max(hi, isFiniteNum(numVal) ? numVal : hi) + pad;
      const domSpan = Math.max(1e-9, domMax - domMin);

      const xMap = (v) => rx0 + ((v - domMin) / domSpan) * rw;
      const yMap = (d) => ry1 - clamp(d, 0, 1) * rh;

      // Baseline & top guide
      cardG.appendChild(el('line', { class: 'svg2d-axis-line', x1: rx0, y1: ry1, x2: rx1, y2: ry1, 'stroke-width': 1 }));
      cardG.appendChild(
        el('line', { class: 'svg2d-grid-line', x1: rx0, y1: ry0, x2: rx1, y2: ry0, 'stroke-dasharray': '3,3' })
      );

      // Sample exact Derringer-Suich ramp path across domain
      const samples = [];
      const nSteps = 60;
      for (let k = 0; k <= nSteps; k++) {
        const xv = domMin + (k / nSteps) * domSpan;
        samples.push([xv, evalDerringerSuich(xv, item.goal, lo, hi, item.wLow, item.wHigh)]);
      }
      // Ensure exact sharp corners at lower, target, upper are present
      const keyXs = [lo - 1e-7 * rawSpan, lo, lo + 1e-7 * rawSpan, hi - 1e-7 * rawSpan, hi, hi + 1e-7 * rawSpan];
      if (goalInfo.kind === 'Target' && isFiniteNum(goalInfo.target)) keyXs.push(goalInfo.target);
      for (const kx of keyXs) {
        if (kx >= domMin && kx <= domMax) {
          samples.push([kx, evalDerringerSuich(kx, item.goal, lo, hi, item.wLow, item.wHigh)]);
        }
      }
      samples.sort((a, b) => a[0] - b[0]);

      const lineD = samples
        .map(([xv, dv], i) => `${i === 0 ? 'M' : 'L'} ${xMap(xv).toFixed(1)} ${yMap(dv).toFixed(1)}`)
        .join(' ');
      const fillD = `${lineD} L ${xMap(samples[samples.length - 1][0]).toFixed(1)} ${ry1.toFixed(1)} L ${xMap(samples[0][0]).toFixed(1)} ${ry1.toFixed(1)} Z`;

      cardG.appendChild(el('path', { d: fillD, fill: tintFill }));
      cardG.appendChild(
        el('path', {
          d: lineD,
          fill: 'none',
          stroke: theme.ink,
          'stroke-width': 1.85,
          'stroke-dasharray': goalInfo.kind === 'None' ? '4,3' : null,
          'stroke-linejoin': 'round',
          'data-pub-stroke': '#0f172a',
        })
      );

      // Range tick labels at lower & upper
      cardG.appendChild(el('line', { class: 'svg2d-tick-line', x1: xMap(lo), y1: ry1, x2: xMap(lo), y2: ry1 + 4 }));
      cardG.appendChild(el('line', { class: 'svg2d-tick-line', x1: xMap(hi), y1: ry1, x2: xMap(hi), y2: ry1 + 4 }));
      cardG.appendChild(
        el('text', { class: 'svg2d-tick-label', x: rx0, y: ry1 + 14, 'text-anchor': 'start', 'font-size': 9.2 }, formatNum(lo, 2))
      );
      cardG.appendChild(
        el('text', { class: 'svg2d-tick-label', x: rx1, y: ry1 + 14, 'text-anchor': 'end', 'font-size': 9.2 }, formatNum(hi, 2))
      );

      // Optimal red/blue dot & vertical drop hairline
      if (isFiniteNum(numVal)) {
        const px = xMap(numVal);
        const py = yMap(item.desirability);
        cardG.appendChild(
          el('line', {
            x1: px,
            y1: py,
            x2: px,
            y2: ry1,
            stroke: dotCol,
            'stroke-width': 1.2,
            'stroke-dasharray': '2.5,2.5',
            opacity: 0.75,
          })
        );
        cardG.appendChild(
          el('circle', {
            cx: px,
            cy: py,
            r: 5.2,
            fill: dotCol,
            stroke: '#ffffff',
            'stroke-width': 1.6,
          })
        );
        cardG.appendChild(
          el(
            'text',
            {
              x: cx + actualCardW / 2,
              y: cy + cardH - 10,
              'text-anchor': 'middle',
              fill: dotCol,
              'font-size': 11,
              'font-weight': 700,
              'font-variant-numeric': 'tabular-nums',
            },
            `${formatNum(numVal, 3)}${item.units ? ' ' + item.units : ''}`
          )
        );
      }
    }

    bindTooltip(
      cardG,
      tooltipHtml(`${item.isFactor ? 'Factor' : 'Response'}: ${item.name}`, [
        ['Goal', goalText],
        ['Optimal Value', item.isCategoric ? String(item.value) : `${formatNum(Number(item.value), 4)}${item.units ? ' ' + item.units : ''}`],
        !item.isCategoric ? ['Range', `[${formatNum(item.lower, 3)}, ${formatNum(item.upper, 3)}]`] : null,
        ['Desirability d', formatNum(item.desirability, 4)],
        ['Importance', `${item.importance} / 5`],
      ]),
      theme.name
    );

    svg.appendChild(cardG);
  });

  return svg;
}

// ============================================================================
// 21. Renderer 15: Desirability Bar Graph (Individual d_i + Combined D)
// ============================================================================

export function renderDesirabilityBars(container, solution, options = {}) {
  const sol = solution?.solution ?? solution;
  const indiv = sol?.individual_desirabilities ?? sol?.individualDesirabilities ?? [];
  const overallD = sol?.overall_desirability ?? sol?.overallDesirability;
  const rank = sol?.rank;
  const title = options.title ?? 'Desirability Bar Graph';
  const subtitle =
    options.subtitle ??
    (rank ? `Solution #${rank} • Individual Desirabilities (d_i) & Combined Desirability (D)` : 'Individual Desirabilities (d_i) & Combined Desirability (D)');

  if (indiv.length === 0 && !isFiniteNum(overallD)) {
    return drawEmptyState(container, 'No desirability results available', { ...options, title });
  }

  const rows = indiv.map((d) => ({
    name: d.name ?? 'Item',
    isFactor: Boolean(d.is_factor ?? d.isFactor),
    value: d.value,
    desirability: clamp(isFiniteNum(d.desirability) ? d.desirability : 0, 0, 1),
    goal: normalizeGoalKind(d.goal).kind,
    importance: d.importance ?? 3,
    isCombined: false,
  }));

  if (isFiniteNum(overallD)) {
    rows.push({
      name: 'Combined (D)',
      isFactor: false,
      value: overallD,
      desirability: clamp(overallD, 0, 1),
      goal: 'Geometric Mean',
      importance: null,
      isCombined: true,
    });
  }

  const width = options.width ?? 620;
  const rowStep = 30;
  const mTop = 62;
  const mBottom = 48;
  const height = options.height ?? Math.max(260, mTop + mBottom + rows.length * rowStep + 20);

  const { svg, theme } = createSvgRoot(container, width, height, { ...options, title });
  drawTitleHeader(svg, width, title, subtitle);

  const mLeft = computeLeftMargin(rows.map((r) => r.name), 108);
  const mRight = 60;
  const pw = width - mLeft - mRight;
  const ph = height - mTop - mBottom;
  const xScale = (v) => mLeft + clamp(v, 0, 1) * pw;

  svg.appendChild(el('rect', { class: 'svg2d-plot-bg', x: mLeft, y: mTop, width: pw, height: ph }));

  for (const tk of [0, 0.2, 0.4, 0.6, 0.8, 1.0]) {
    const px = xScale(tk);
    svg.appendChild(el('line', { class: 'svg2d-grid-line', x1: px, y1: mTop, x2: px, y2: mTop + ph }));
    svg.appendChild(el('line', { class: 'svg2d-tick-line', x1: px, y1: mTop + ph, x2: px, y2: mTop + ph + 5 }));
    svg.appendChild(
      el('text', { class: 'svg2d-tick-label', x: px, y: mTop + ph + 18, 'text-anchor': 'middle' }, tk.toFixed(1))
    );
  }
  svg.appendChild(
    el('path', { class: 'svg2d-axis-line', d: `M ${mLeft} ${mTop} L ${mLeft} ${mTop + ph} L ${mLeft + pw} ${mTop + ph}` })
  );
  svg.appendChild(
    el('text', { class: 'svg2d-axis-label', x: mLeft + pw / 2, y: height - 10, 'text-anchor': 'middle' }, 'Desirability (0 = Unacceptable, 1 = Ideal)')
  );

  // Legend top-right
  const lx = width - 254;
  svg.appendChild(el('rect', { x: lx, y: 14, width: 9, height: 9, rx: 2, fill: '#e11d48' }));
  svg.appendChild(el('text', { class: 'svg2d-legend-text', x: lx + 13, y: 22 }, 'Factor'));
  svg.appendChild(el('rect', { x: lx + 64, y: 14, width: 9, height: 9, rx: 2, fill: '#0284c7' }));
  svg.appendChild(el('text', { class: 'svg2d-legend-text', x: lx + 77, y: 22 }, 'Response'));
  svg.appendChild(el('rect', { x: lx + 146, y: 14, width: 9, height: 9, rx: 2, fill: '#059669' }));
  svg.appendChild(el('text', { class: 'svg2d-legend-text', x: lx + 159, y: 22 }, 'Combined D'));

  const rowH = ph / rows.length;
  const barH = clamp(rowH * 0.62, 12, 22);

  rows.forEach((row, idx) => {
    const cy = mTop + (idx + 0.5) * rowH;

    if (row.isCombined && idx > 0) {
      const sepY = mTop + idx * rowH;
      svg.appendChild(
        el('line', {
          x1: mLeft - 6,
          y1: sepY,
          x2: mLeft + pw + 6,
          y2: sepY,
          stroke: theme.border,
          'stroke-width': 1.2,
          'stroke-dasharray': '4,3',
          'data-pub-stroke': '#94a3b8',
        })
      );
    }

    const col = row.isCombined ? '#059669' : row.isFactor ? '#e11d48' : '#0284c7';
    const bw = Math.max(2, xScale(row.desirability) - mLeft);

    svg.appendChild(
      el(
        'text',
        {
          class: 'svg2d-tick-label',
          x: mLeft - 8,
          y: cy + 3.5,
          'text-anchor': 'end',
          'font-weight': row.isCombined ? 700 : 600,
          fill: row.isCombined ? '#059669' : theme.inkSecondary,
          'data-pub-fill': row.isCombined ? '#059669' : '#334155',
        },
        row.name
      )
    );

    const bar = el('rect', {
      class: 'svg2d-interactive',
      x: mLeft,
      y: cy - barH / 2,
      width: bw,
      height: barH,
      rx: 4,
      fill: col,
      opacity: row.isCombined ? 1 : 0.88,
    });
    bindTooltip(
      bar,
      tooltipHtml(row.name, [
        ['Category', row.isCombined ? 'Combined Desirability' : row.isFactor ? 'Factor' : 'Response'],
        ['Goal', row.goal],
        isFiniteNum(row.value) && !row.isCombined ? ['Value', formatNum(row.value, 4)] : null,
        ['Desirability', row.desirability.toFixed(4)],
        row.importance ? ['Importance', `${row.importance} / 5`] : null,
      ]),
      theme.name
    );
    svg.appendChild(bar);

    svg.appendChild(
      el(
        'text',
        {
          x: mLeft + bw + 7,
          y: cy + 3.5,
          'text-anchor': 'start',
          fill: row.isCombined ? '#059669' : theme.ink,
          'font-size': row.isCombined ? 11 : 10.2,
          'font-weight': 700,
          'font-variant-numeric': 'tabular-nums',
          'data-pub-fill': row.isCombined ? '#059669' : '#0f172a',
        },
        row.desirability.toFixed(3)
      )
    );
  });

  return svg;
}

// ============================================================================
// 22. Renderer 16 (Bonus): Post-Hoc Multiple Comparison Means & CLD Letters Plot
// ============================================================================

export function renderPostHocPlot(container, report, options = {}) {
  const levels = report?.levels ?? [];
  const fName = report?.factor_name ?? report?.factorName ?? 'Factor';
  const rName = report?.response_name ?? report?.responseName ?? 'Response';
  const method = report?.method ?? 'TukeyHsd';
  const alpha = isFiniteNum(report?.alpha) ? report.alpha : 0.05;
  const confPct = Math.round((1 - alpha) * 100);
  const title = options.title ?? `Post-Hoc Means & Grouping (${method}) — ${fName}`;
  const subtitle =
    options.subtitle ?? `Means that do not share a letter are significantly different (α = ${alpha})`;

  if (levels.length === 0) {
    return drawEmptyState(container, 'No post-hoc level means available', { ...options, title });
  }

  const allY = [];
  for (const lv of levels) {
    if (isFiniteNum(lv.ls_mean)) allY.push(lv.ls_mean);
    if (isFiniteNum(lv.ci_low)) allY.push(lv.ci_low);
    if (isFiniteNum(lv.ci_high)) allY.push(lv.ci_high);
  }
  const yInfo = niceScale(Math.min(...allY), Math.max(...allY), 7, { pad: 0.14 });

  const width = options.width ?? 620;
  const height = options.height ?? 400;
  const { svg, theme } = createSvgRoot(container, width, height, { ...options, title });
  const headerBottom = drawTitleHeader(svg, width, title, subtitle);

  const mLeft = computeLeftMargin(yInfo.ticks.map((v) => formatTick(v, yInfo.step)), 64);
  const mRight = 26;
  const mTop = Math.max(headerBottom + 14, 52);
  const mBottom = levels.length > 6 ? 68 : 52;
  const pw = width - mLeft - mRight;
  const ph = height - mTop - mBottom;

  const xScale = (i) => mLeft + ((i + 0.5) / levels.length) * pw;
  const yScale = (v) => mTop + ph - ((v - yInfo.min) / (yInfo.max - yInfo.min)) * ph;

  drawCartesianFrame(svg, {
    x0: mLeft,
    y0: mTop,
    pw,
    ph,
    xScale,
    yScale,
    xTicks: levels.map((l, i) => ({ value: i, label: l.level })),
    yTicks: yInfo.ticks,
    yTickFormat: (v) => formatTick(v, yInfo.step),
    xLabel: fName,
    yLabel: `LS Mean — ${rName}`,
    xGrid: false,
    xTickRotate: levels.length > 6 ? -28 : 0,
  });

  const capW = clamp((pw / levels.length) * 0.16, 7, 16);

  levels.forEach((lv, i) => {
    const cx = xScale(i);
    const cy = yScale(lv.ls_mean);
    const col = SERIES_PALETTE[i % SERIES_PALETTE.length];

    let topY = cy;
    if (isFiniteNum(lv.ci_low) && isFiniteNum(lv.ci_high)) {
      const yLo = yScale(lv.ci_low);
      const yHi = yScale(lv.ci_high);
      topY = Math.min(yLo, yHi);
      svg.appendChild(el('line', { x1: cx, y1: yHi, x2: cx, y2: yLo, stroke: col, 'stroke-width': 2 }));
      svg.appendChild(el('line', { x1: cx - capW / 2, y1: yHi, x2: cx + capW / 2, y2: yHi, stroke: col, 'stroke-width': 2 }));
      svg.appendChild(el('line', { x1: cx - capW / 2, y1: yLo, x2: cx + capW / 2, y2: yLo, stroke: col, 'stroke-width': 2 }));
    }

    const pt = el('circle', {
      class: 'svg2d-interactive',
      cx,
      cy,
      r: 5.2,
      fill: col,
      stroke: '#ffffff',
      'stroke-width': 1.6,
    });
    bindTooltip(
      pt,
      tooltipHtml(`${fName}: ${lv.level} (n=${lv.n ?? '?'})`, [
        ['LS Mean', formatNum(lv.ls_mean, 4)],
        ['Std Error', formatNum(lv.std_error, 4)],
        [`${confPct}% CI`, `[${formatNum(lv.ci_low, 4)}, ${formatNum(lv.ci_high, 4)}]`],
        ['Grouping (CLD)', lv.grouping_letters ?? '—'],
      ]),
      theme.name
    );
    svg.appendChild(pt);

    if (lv.grouping_letters) {
      const cldText = String(lv.grouping_letters);
      const bw = Math.max(22, estimateTextWidth(cldText, 11) + 12);
      const by = Math.max(mTop + 14, topY - 14);
      svg.appendChild(
        el('rect', {
          class: 'svg2d-badge-bg',
          x: cx - bw / 2,
          y: by - 11,
          width: bw,
          height: 18,
          rx: 5,
          stroke: col,
          'stroke-width': 1.1,
        })
      );
      svg.appendChild(
        el(
          'text',
          {
            x: cx,
            y: by + 2,
            'text-anchor': 'middle',
            fill: col,
            'font-size': 11,
            'font-weight': 700,
          },
          cldText
        )
      );
    }
  });

  return svg;
}

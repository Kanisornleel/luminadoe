/**
 * LuminaDOE — Publication-Grade 3D Response Surface Renderer
 * Zero external dependencies: Pure ES2022 + Native WebGL2 with seamless
 * high-DPI 2D Canvas Painter's-Algorithm fallback.
 *
 * Primary API:
 *   createSurface3D(container, data, options = {}) -> Surface3DHandle
 */

import { downloadBase64 } from "../api.js";

// ---------------------------------------------------------------------------
// Constants, View Presets & Scientific Colormaps
// ---------------------------------------------------------------------------

const Z_MIN_W = -0.65;
const Z_MAX_W = 0.65;
const Z_SPAN_W = Z_MAX_W - Z_MIN_W;
const FOV_Y_RAD = (34 * Math.PI) / 180;
const BASE_CAM_DIST = 5.15;
const MIN_ZOOM = 0.45;
const MAX_ZOOM = 2.85;
const MIN_ELEV = (-89 * Math.PI) / 180;
const MAX_ELEV = (89 * Math.PI) / 180;

export const VIEW_PRESETS = Object.freeze({
  isometric: Object.freeze({ azimuth: (-56 * Math.PI) / 180, elevation: (26 * Math.PI) / 180, zoom: 1.0 }),
  top: Object.freeze({ azimuth: -Math.PI / 2, elevation: (88.5 * Math.PI) / 180, zoom: 1.08 }),
  front: Object.freeze({ azimuth: -Math.PI / 2, elevation: (4 * Math.PI) / 180, zoom: 1.02 }),
  side: Object.freeze({ azimuth: 0, elevation: (4 * Math.PI) / 180, zoom: 1.02 }),
});

const COLORMAP_STOPS = Object.freeze({
  "design-expert": [
    [0.0, [28, 65, 198]],
    [0.18, [20, 140, 232]],
    [0.34, [24, 198, 190]],
    [0.5, [52, 206, 92]],
    [0.66, [186, 226, 42]],
    [0.78, [252, 204, 28]],
    [0.9, [246, 120, 26]],
    [1.0, [214, 34, 38]],
  ],
  viridis: [
    [0.0, [68, 1, 84]],
    [0.14, [72, 40, 120]],
    [0.29, [62, 73, 137]],
    [0.43, [49, 104, 142]],
    [0.57, [38, 130, 142]],
    [0.71, [53, 183, 121]],
    [0.86, [144, 215, 67]],
    [1.0, [253, 231, 37]],
  ],
  plasma: [
    [0.0, [13, 8, 135]],
    [0.17, [83, 2, 163]],
    [0.33, [139, 10, 165]],
    [0.5, [185, 50, 137]],
    [0.67, [219, 92, 104]],
    [0.83, [244, 136, 73]],
    [0.93, [254, 188, 43]],
    [1.0, [240, 249, 33]],
  ],
  thermal: [
    [0.0, [16, 14, 48]],
    [0.2, [86, 18, 110]],
    [0.4, [168, 34, 92]],
    [0.6, [226, 82, 38]],
    [0.8, [250, 166, 24]],
    [1.0, [254, 246, 178]],
  ],
});

export const COLORMAPS = Object.freeze(Object.keys(COLORMAP_STOPS));

const LUT_CACHE = new Map();

function resolveColormapName(name) {
  return COLORMAP_STOPS[name] ? name : "design-expert";
}

function getColormapLUT(name) {
  const key = resolveColormapName(name);
  let lut = LUT_CACHE.get(key);
  if (lut) return lut;
  const stops = COLORMAP_STOPS[key];
  lut = new Uint8Array(256 * 4);
  for (let i = 0; i < 256; i++) {
    const t = i / 255;
    let s0 = stops[0];
    let s1 = stops[stops.length - 1];
    for (let j = 0; j < stops.length - 1; j++) {
      if (t >= stops[j][0] && t <= stops[j + 1][0]) {
        s0 = stops[j];
        s1 = stops[j + 1];
        break;
      }
    }
    const span = s1[0] - s0[0];
    const u = span > 1e-9 ? (t - s0[0]) / span : 0;
    const o = i * 4;
    lut[o] = Math.round(s0[1][0] + (s1[1][0] - s0[1][0]) * u);
    lut[o + 1] = Math.round(s0[1][1] + (s1[1][1] - s0[1][1]) * u);
    lut[o + 2] = Math.round(s0[1][2] + (s1[1][2] - s0[1][2]) * u);
    lut[o + 3] = 255;
  }
  LUT_CACHE.set(key, lut);
  return lut;
}

/**
 * Sample RGB color [0..255, 0..255, 0..255] from a named colormap at normalized t in [0, 1].
 */
export function sampleColormap(name, t) {
  const lut = getColormapLUT(name);
  const clamped = Number.isFinite(t) ? Math.max(0, Math.min(1, t)) : 0.5;
  const idx = Math.round(clamped * 255) * 4;
  return [lut[idx], lut[idx + 1], lut[idx + 2]];
}

// ---------------------------------------------------------------------------
// Theme Palettes (On-Screen Light / Dark + Publication Export)
// ---------------------------------------------------------------------------

function getPalette(theme, isExport = false) {
  if (isExport || theme !== "dark") {
    return {
      isDark: false,
      isExport,
      wallFillGL: isExport ? [0.955, 0.968, 0.984, 0.55] : [0.945, 0.962, 0.985, 0.42],
      wallFillCSS: isExport ? "rgba(243, 247, 251, 0.65)" : "rgba(241, 245, 251, 0.48)",
      gridLineGL: isExport ? [0.56, 0.64, 0.74, 0.42] : [0.48, 0.56, 0.67, 0.34],
      gridLineCSS: isExport ? "rgba(148, 163, 184, 0.52)" : "rgba(100, 116, 139, 0.34)",
      boxEdgeGL: isExport ? [0.22, 0.29, 0.39, 0.82] : [0.24, 0.32, 0.44, 0.72],
      boxEdgeCSS: isExport ? "rgba(51, 65, 85, 0.85)" : "rgba(51, 65, 85, 0.72)",
      axisSpineCSS: isExport ? "#0f172a" : "#1e293b",
      tickCSS: isExport ? "#1e293b" : "#334155",
      labelCSS: isExport ? "#0f172a" : "#0f172a",
      mutedCSS: isExport ? "#475569" : "#475569",
      cbarBorderCSS: isExport ? "#334155" : "rgba(51, 65, 85, 0.55)",
      haloCSS: isExport ? "rgba(255, 255, 255, 0.9)" : "rgba(248, 250, 252, 0.82)",
      stemAboveGL: [0.35, 0.08, 0.12, 0.88],
      stemBelowGL: [0.68, 0.24, 0.48, 0.78],
      stemAboveCSS: "rgba(127, 29, 29, 0.85)",
      stemBelowCSS: "rgba(190, 24, 93, 0.72)",
      wireRGB: [0.06, 0.09, 0.16],
      isoRGB: [0.07, 0.1, 0.17],
      hoverMarkerFill: "#ffffff",
      hoverMarkerStroke: "#0f172a",
      hoverDropCSS: "rgba(15, 23, 42, 0.52)",
    };
  }
  return {
    isDark: true,
    isExport: false,
    wallFillGL: [0.09, 0.14, 0.24, 0.34],
    wallFillCSS: "rgba(20, 32, 56, 0.38)",
    gridLineGL: [0.58, 0.72, 0.88, 0.24],
    gridLineCSS: "rgba(148, 163, 184, 0.24)",
    boxEdgeGL: [0.68, 0.8, 0.94, 0.58],
    boxEdgeCSS: "rgba(186, 210, 238, 0.56)",
    axisSpineCSS: "#cbd5e1",
    tickCSS: "#cbd5e1",
    labelCSS: "#f1f5f9",
    mutedCSS: "#94a3b8",
    cbarBorderCSS: "rgba(148, 163, 184, 0.55)",
    haloCSS: "rgba(15, 23, 42, 0.78)",
    stemAboveGL: [0.98, 0.52, 0.52, 0.9],
    stemBelowGL: [0.96, 0.6, 0.82, 0.8],
    stemAboveCSS: "rgba(252, 165, 165, 0.9)",
    stemBelowCSS: "rgba(244, 114, 182, 0.78)",
    wireRGB: [0.04, 0.06, 0.12],
    isoRGB: [0.04, 0.07, 0.13],
    hoverMarkerFill: "#38bdf8",
    hoverMarkerStroke: "#ffffff",
    hoverDropCSS: "rgba(226, 232, 240, 0.62)",
  };
}

// ---------------------------------------------------------------------------
// Scoped Stylesheet Injection (Self-Contained Liquid Glass Controls)
// ---------------------------------------------------------------------------

const STYLE_ID = "luminadoe-surface3d-styles";

function ensureStylesInjected() {
  if (typeof document === "undefined" || !document.head) return;
  if (document.getElementById(STYLE_ID)) return;
  const style = document.createElement("style");
  style.id = STYLE_ID;
  style.textContent = `
.doe-s3d-root {
  position: relative;
  width: 100%;
  height: 100%;
  min-height: 360px;
  overflow: hidden;
  user-select: none;
  -webkit-user-select: none;
  touch-action: none;
  border-radius: inherit;
  font-family: -apple-system, BlinkMacSystemFont, "Segoe UI", Roboto, "Helvetica Neue", Arial, sans-serif;
  outline: none;
}
.doe-s3d-root:focus-visible {
  box-shadow: inset 0 0 0 2px rgba(2, 132, 199, 0.55);
}
.doe-s3d-canvas {
  position: absolute;
  inset: 0;
  width: 100%;
  height: 100%;
  display: block;
}
.doe-s3d-overlay {
  pointer-events: auto;
  cursor: grab;
}
.doe-s3d-root.is-dragging .doe-s3d-overlay {
  cursor: grabbing;
}
.doe-s3d-toolbar {
  position: absolute;
  top: 10px;
  left: 12px;
  z-index: 4;
  display: inline-flex;
  align-items: center;
  gap: 3px;
  padding: 3px;
  border-radius: 999px;
  background: rgba(255, 255, 255, 0.74);
  backdrop-filter: blur(14px) saturate(160%);
  -webkit-backdrop-filter: blur(14px) saturate(160%);
  border: 1px solid rgba(15, 23, 42, 0.11);
  box-shadow: 0 4px 16px rgba(15, 23, 42, 0.08), inset 0 1px 0 rgba(255, 255, 255, 0.85);
}
.doe-s3d-root[data-theme="dark"] .doe-s3d-toolbar {
  background: rgba(15, 23, 42, 0.68);
  border-color: rgba(148, 163, 184, 0.24);
  box-shadow: 0 4px 18px rgba(2, 6, 23, 0.45), inset 0 1px 0 rgba(255, 255, 255, 0.12);
}
.doe-s3d-btn {
  appearance: none;
  border: none;
  background: transparent;
  color: #334155;
  font-size: 11.5px;
  font-weight: 600;
  letter-spacing: 0.01em;
  line-height: 1;
  padding: 5px 10px;
  border-radius: 999px;
  cursor: pointer;
  transition: background-color 140ms ease, color 140ms ease, box-shadow 140ms ease;
}
.doe-s3d-btn:hover {
  background: rgba(2, 132, 199, 0.11);
  color: #0f172a;
}
.doe-s3d-btn.is-active {
  background: #0284c7;
  color: #ffffff;
  box-shadow: 0 1px 6px rgba(2, 132, 199, 0.35);
}
.doe-s3d-root[data-theme="dark"] .doe-s3d-btn {
  color: #cbd5e1;
}
.doe-s3d-root[data-theme="dark"] .doe-s3d-btn:hover {
  background: rgba(56, 189, 248, 0.18);
  color: #f8fafc;
}
.doe-s3d-root[data-theme="dark"] .doe-s3d-btn.is-active {
  background: #0ea5e9;
  color: #082f49;
  box-shadow: 0 1px 8px rgba(56, 189, 248, 0.38);
}
.doe-s3d-chip {
  position: absolute;
  left: 12px;
  bottom: 10px;
  z-index: 4;
  max-width: calc(100% - 110px);
  padding: 5px 11px;
  border-radius: 10px;
  font-size: 11.5px;
  line-height: 1.35;
  font-variant-numeric: tabular-nums;
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
  pointer-events: none;
  color: #1e293b;
  background: rgba(255, 255, 255, 0.78);
  backdrop-filter: blur(14px) saturate(160%);
  -webkit-backdrop-filter: blur(14px) saturate(160%);
  border: 1px solid rgba(15, 23, 42, 0.11);
  box-shadow: 0 4px 14px rgba(15, 23, 42, 0.08), inset 0 1px 0 rgba(255, 255, 255, 0.85);
}
.doe-s3d-root[data-theme="dark"] .doe-s3d-chip {
  color: #e2e8f0;
  background: rgba(15, 23, 42, 0.74);
  border-color: rgba(148, 163, 184, 0.24);
  box-shadow: 0 4px 16px rgba(2, 6, 23, 0.48), inset 0 1px 0 rgba(255, 255, 255, 0.1);
}
.doe-s3d-chip strong {
  font-weight: 600;
  color: #0f172a;
}
.doe-s3d-root[data-theme="dark"] .doe-s3d-chip strong {
  color: #f8fafc;
}
.doe-s3d-chip .doe-s3d-dot {
  display: inline-block;
  width: 8px;
  height: 8px;
  border-radius: 50%;
  margin-right: 6px;
  vertical-align: -1px;
}
.doe-s3d-empty {
  position: absolute;
  inset: 0;
  display: flex;
  align-items: center;
  justify-content: center;
  text-align: center;
  padding: 24px;
  font-size: 13px;
  color: #64748b;
  pointer-events: none;
}
.doe-s3d-root[data-theme="dark"] .doe-s3d-empty {
  color: #94a3b8;
}
`;
  document.head.appendChild(style);
}

// ---------------------------------------------------------------------------
// Nice Tick Generation & Formatting
// ---------------------------------------------------------------------------

function niceNum(range, round) {
  if (!Number.isFinite(range) || range <= 0) return 1;
  const exp = Math.floor(Math.log10(range));
  const frac = range / Math.pow(10, exp);
  let niceFrac;
  if (round) {
    if (frac < 1.5) niceFrac = 1;
    else if (frac < 3) niceFrac = 2;
    else if (frac < 7) niceFrac = 5;
    else niceFrac = 10;
  } else {
    if (frac <= 1) niceFrac = 1;
    else if (frac <= 2) niceFrac = 2;
    else if (frac <= 5) niceFrac = 5;
    else niceFrac = 10;
  }
  return niceFrac * Math.pow(10, exp);
}

function generateNiceTicks(minVal, maxVal, targetCount = 5) {
  if (!Number.isFinite(minVal) || !Number.isFinite(maxVal)) {
    return { ticks: [0], step: 1 };
  }
  const span = maxVal - minVal;
  if (Math.abs(span) < 1e-12) {
    return { ticks: [minVal], step: Math.max(Math.abs(minVal) * 0.1, 1) };
  }
  const step = niceNum(span / Math.max(1, targetCount - 1), true);
  const start = Math.ceil((minVal - step * 1e-6) / step) * step;
  const end = maxVal + step * 1e-6;
  const ticks = [];
  for (let v = start; v <= end && ticks.length < 32; v += step) {
    const cleaned = Math.abs(v) < step * 1e-7 ? 0 : v;
    ticks.push(cleaned);
  }
  if (ticks.length < 2) {
    return { ticks: [minVal, maxVal], step: span };
  }
  return { ticks, step };
}

function formatNumber(val, stepHint) {
  if (!Number.isFinite(val)) return "—";
  const v = Math.abs(val) < 1e-12 ? 0 : val;
  const absV = Math.abs(v);
  if (absV > 0 && (absV >= 1e5 || absV < 1e-3)) {
    return v.toExponential(2);
  }
  if (Number.isFinite(stepHint) && stepHint > 0) {
    const decimals = Math.max(0, Math.min(5, -Math.floor(Math.log10(stepHint) - 1e-9)));
    const fixed = v.toFixed(decimals);
    return fixed === "-0" ? "0" : fixed;
  }
  const s = v.toPrecision(4);
  const num = Number(s);
  return String(Math.abs(num) < 1e-12 ? 0 : num);
}

// ---------------------------------------------------------------------------
// 4x4 Column-Major Matrix Math & Camera Projection
// ---------------------------------------------------------------------------

function mat4Multiply(a, b) {
  const out = new Float32Array(16);
  for (let col = 0; col < 4; col++) {
    const b0 = b[col * 4];
    const b1 = b[col * 4 + 1];
    const b2 = b[col * 4 + 2];
    const b3 = b[col * 4 + 3];
    out[col * 4] = a[0] * b0 + a[4] * b1 + a[8] * b2 + a[12] * b3;
    out[col * 4 + 1] = a[1] * b0 + a[5] * b1 + a[9] * b2 + a[13] * b3;
    out[col * 4 + 2] = a[2] * b0 + a[6] * b1 + a[10] * b2 + a[14] * b3;
    out[col * 4 + 3] = a[3] * b0 + a[7] * b1 + a[11] * b2 + a[15] * b3;
  }
  return out;
}

function mat4Invert(m) {
  const out = new Float32Array(16);
  const a00 = m[0], a01 = m[1], a02 = m[2], a03 = m[3];
  const a10 = m[4], a11 = m[5], a12 = m[6], a13 = m[7];
  const a20 = m[8], a21 = m[9], a22 = m[10], a23 = m[11];
  const a30 = m[12], a31 = m[13], a32 = m[14], a33 = m[15];

  const b00 = a00 * a11 - a01 * a10;
  const b01 = a00 * a12 - a02 * a10;
  const b02 = a00 * a13 - a03 * a10;
  const b03 = a01 * a12 - a02 * a11;
  const b04 = a01 * a13 - a03 * a11;
  const b05 = a02 * a13 - a03 * a12;
  const b06 = a20 * a31 - a21 * a30;
  const b07 = a20 * a32 - a22 * a30;
  const b08 = a20 * a33 - a23 * a30;
  const b09 = a21 * a32 - a22 * a31;
  const b10 = a21 * a33 - a23 * a31;
  const b11 = a22 * a33 - a23 * a32;

  let det = b00 * b11 - b01 * b10 + b02 * b09 + b03 * b08 - b04 * b07 + b05 * b06;
  if (Math.abs(det) < 1e-12) return null;
  det = 1.0 / det;

  out[0] = (a11 * b11 - a12 * b10 + a13 * b09) * det;
  out[1] = (a02 * b10 - a01 * b11 - a03 * b09) * det;
  out[2] = (a31 * b05 - a32 * b04 + a33 * b03) * det;
  out[3] = (a22 * b04 - a21 * b05 - a23 * b03) * det;
  out[4] = (a12 * b08 - a10 * b11 - a13 * b07) * det;
  out[5] = (a00 * b11 - a02 * b08 + a03 * b07) * det;
  out[6] = (a32 * b02 - a30 * b05 - a33 * b01) * det;
  out[7] = (a20 * b05 - a22 * b02 + a23 * b01) * det;
  out[8] = (a10 * b10 - a11 * b08 + a13 * b06) * det;
  out[9] = (a01 * b08 - a00 * b10 - a03 * b06) * det;
  out[10] = (a30 * b04 - a31 * b02 + a33 * b00) * det;
  out[11] = (a21 * b02 - a20 * b04 - a23 * b00) * det;
  out[12] = (a11 * b07 - a10 * b09 - a12 * b06) * det;
  out[13] = (a00 * b09 - a01 * b07 + a02 * b06) * det;
  out[14] = (a31 * b01 - a30 * b03 - a32 * b00) * det;
  out[15] = (a20 * b03 - a21 * b01 + a22 * b00) * det;
  return out;
}

function normalize3(x, y, z) {
  const len = Math.hypot(x, y, z);
  if (len < 1e-12) return [0, 0, 1];
  return [x / len, y / len, z / len];
}

function cross3(a, b) {
  return [
    a[1] * b[2] - a[2] * b[1],
    a[2] * b[0] - a[0] * b[2],
    a[0] * b[1] - a[1] * b[0],
  ];
}

function dot3(a, b) {
  return a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
}

function computeLayout(width, height, isExport) {
  const cbarW = Math.max(70, Math.min(92, width * 0.145));
  const padLeft = Math.max(52, Math.min(74, width * 0.095));
  const padRight = cbarW + 18;
  const padTop = isExport ? 32 : 44;
  const padBottom = isExport ? 44 : 52;
  const plotW = Math.max(80, width - padLeft - padRight);
  const plotH = Math.max(80, height - padTop - padBottom);
  const cx = padLeft + plotW * 0.5;
  const cy = padTop + plotH * 0.5;
  return { cbarW, padLeft, padRight, padTop, padBottom, plotW, plotH, cx, cy };
}

function computeCameraState(cam, width, height, isExport = false) {
  const layout = computeLayout(width, height, isExport);
  const az = cam.azimuth;
  const el = Math.max(MIN_ELEV, Math.min(MAX_ELEV, cam.elevation));
  const zoom = Math.max(MIN_ZOOM, Math.min(MAX_ZOOM, cam.zoom));
  const dist = BASE_CAM_DIST / zoom;

  const cosEl = Math.cos(el);
  const sinEl = Math.sin(el);
  const cosAz = Math.cos(az);
  const sinAz = Math.sin(az);

  const eye = [dist * cosEl * cosAz, dist * cosEl * sinAz, dist * sinEl];
  // Z-up spherical orbit basis
  const forward = normalize3(-eye[0], -eye[1], -eye[2]);
  const right = normalize3(-sinAz, cosAz, 0);
  const up = normalize3(...cross3(right, forward));

  // Column-major view matrix (OpenGL looks along -Z in view space)
  const view = new Float32Array([
    right[0], up[0], -forward[0], 0,
    right[1], up[1], -forward[1], 0,
    right[2], up[2], -forward[2], 0,
    -dot3(right, eye), -dot3(up, eye), dot3(forward, eye), 1,
  ]);

  // Isotropic perspective projection framed cleanly inside usable plot region
  const scalePx = Math.min(layout.plotW * 0.96, layout.plotH * 1.06);
  const pixelsPerUnit = (1.0 / Math.tan(FOV_Y_RAD * 0.5)) * (scalePx * 0.5);
  const near = 0.25;
  const far = 40.0;
  const nf = 1.0 / (near - far);

  const ndcShiftX = (2 * layout.cx) / Math.max(1, width) - 1;
  const ndcShiftY = 1 - (2 * layout.cy) / Math.max(1, height);

  const proj = new Float32Array(16);
  proj[0] = pixelsPerUnit / Math.max(1, width * 0.5);
  proj[5] = pixelsPerUnit / Math.max(1, height * 0.5);
  proj[8] = -ndcShiftX;
  proj[9] = -ndcShiftY;
  proj[10] = (far + near) * nf;
  proj[11] = -1;
  proj[14] = 2 * far * near * nf;

  const mvp = mat4Multiply(proj, view);
  const invMvp = mat4Invert(mvp);

  // Camera-relative lights (so surface is sculpturally lit at every rotation angle)
  const camBack = [-forward[0], -forward[1], -forward[2]];
  const keyLightDir = normalize3(
    0.42 * right[0] + 0.66 * up[0] + 0.62 * camBack[0],
    0.42 * right[1] + 0.66 * up[1] + 0.62 * camBack[1],
    0.42 * right[2] + 0.66 * up[2] + 0.62 * camBack[2]
  );
  const fillLightDir = normalize3(
    -0.68 * right[0] + 0.22 * up[0] + 0.35 * camBack[0],
    -0.68 * right[1] + 0.22 * up[1] + 0.35 * camBack[1],
    -0.68 * right[2] + 0.22 * up[2] + 0.35 * camBack[2]
  );

  const xBack = eye[0] >= 0 ? -1 : 1;
  const yBack = eye[1] >= 0 ? -1 : 1;
  const zBack = eye[2] >= 0 ? Z_MIN_W : Z_MAX_W;
  const xFront = -xBack;
  const yFront = -yBack;

  return {
    eye,
    forward,
    right,
    up,
    view,
    proj,
    mvp,
    invMvp,
    keyLightDir,
    fillLightDir,
    xBack,
    yBack,
    zBack,
    xFront,
    yFront,
    layout,
    width,
    height,
    zoom,
  };
}

function projectPoint(wx, wy, wz, mvp, width, height) {
  const cx = mvp[0] * wx + mvp[4] * wy + mvp[8] * wz + mvp[12];
  const cy = mvp[1] * wx + mvp[5] * wy + mvp[9] * wz + mvp[13];
  const cz = mvp[2] * wx + mvp[6] * wy + mvp[10] * wz + mvp[14];
  const cw = mvp[3] * wx + mvp[7] * wy + mvp[11] * wz + mvp[15];
  if (Math.abs(cw) < 1e-8) {
    return { x: 0, y: 0, ndcZ: 1, w: 0, visible: false };
  }
  const invW = 1 / cw;
  const ndcX = cx * invW;
  const ndcY = cy * invW;
  const ndcZ = cz * invW;
  return {
    x: (ndcX + 1) * 0.5 * width,
    y: (1 - ndcY) * 0.5 * height,
    ndcZ,
    w: cw,
    visible: cw > 0 && ndcZ >= -1.2 && ndcZ <= 1.2,
  };
}

function viewDepth(wx, wy, wz, view) {
  // Larger (less negative) viewZ is closer to camera
  return view[2] * wx + view[6] * wy + view[10] * wz + view[14];
}

// ---------------------------------------------------------------------------
// Scene Data Normalization, Geometry, Normals & Marching Squares Isolines
// ---------------------------------------------------------------------------

function bilinearSampleZ(xValues, yValues, zGrid, x, y) {
  const nx = xValues.length;
  const ny = yValues.length;
  if (nx < 2 || ny < 2) return NaN;

  const findBracket = (arr, val) => {
    const asc = arr[arr.length - 1] >= arr[0];
    let i0 = 0;
    let i1 = arr.length - 1;
    if (asc) {
      if (val <= arr[0]) return [0, 1, 0];
      if (val >= arr[i1]) return [i1 - 1, i1, 1];
      for (let i = 0; i < arr.length - 1; i++) {
        if (val >= arr[i] && val <= arr[i + 1]) {
          const d = arr[i + 1] - arr[i];
          return [i, i + 1, d !== 0 ? (val - arr[i]) / d : 0];
        }
      }
    } else {
      if (val >= arr[0]) return [0, 1, 0];
      if (val <= arr[i1]) return [i1 - 1, i1, 1];
      for (let i = 0; i < arr.length - 1; i++) {
        if (val <= arr[i] && val >= arr[i + 1]) {
          const d = arr[i + 1] - arr[i];
          return [i, i + 1, d !== 0 ? (val - arr[i]) / d : 0];
        }
      }
    }
    return [0, 1, 0];
  };

  const [ix0, ix1, tx] = findBracket(xValues, x);
  const [iy0, iy1, ty] = findBracket(yValues, y);
  const z00 = zGrid[iy0]?.[ix0];
  const z10 = zGrid[iy0]?.[ix1];
  const z01 = zGrid[iy1]?.[ix0];
  const z11 = zGrid[iy1]?.[ix1];
  if (![z00, z10, z01, z11].every(Number.isFinite)) return NaN;
  const z0 = z00 + (z10 - z00) * tx;
  const z1 = z01 + (z11 - z01) * tx;
  return z0 + (z1 - z0) * ty;
}

function formatAxisTitle(name, units, fallback) {
  const n = (name ?? "").toString().trim();
  const u = (units ?? "").toString().trim();
  if (!n) return fallback;
  return u ? `${n} (${u})` : n;
}

function marchingSquaresCell(z00, z10, z11, z01, level) {
  // Corners: 0=(0,0), 1=(1,0), 2=(1,1), 3=(0,1)
  const b0 = z00 >= level ? 1 : 0;
  const b1 = z10 >= level ? 2 : 0;
  const b2 = z11 >= level ? 4 : 0;
  const b3 = z01 >= level ? 8 : 0;
  const code = b0 | b1 | b2 | b3;
  if (code === 0 || code === 15) return null;

  const interp = (va, vb) => {
    const d = vb - va;
    if (Math.abs(d) < 1e-12) return 0.5;
    return Math.max(0, Math.min(1, (level - va) / d));
  };

  // Edge midpoints in cell-local (u, v) in [0, 1]:
  // edge 0: bottom (0->1), edge 1: right (1->2), edge 2: top (3->2), edge 3: left (0->3)
  const edgePt = (e) => {
    switch (e) {
      case 0: return [interp(z00, z10), 0];
      case 1: return [1, interp(z10, z11)];
      case 2: return [interp(z01, z11), 1];
      case 3: return [0, interp(z00, z01)];
      default: return [0.5, 0.5];
    }
  };

  const pairs = [];
  switch (code) {
    case 1: case 14: pairs.push([3, 0]); break;
    case 2: case 13: pairs.push([0, 1]); break;
    case 3: case 12: pairs.push([3, 1]); break;
    case 4: case 11: pairs.push([1, 2]); break;
    case 5: {
      const center = 0.25 * (z00 + z10 + z11 + z01);
      if (center >= level) { pairs.push([3, 2], [0, 1]); }
      else { pairs.push([3, 0], [1, 2]); }
      break;
    }
    case 6: case 9: pairs.push([0, 2]); break;
    case 7: case 8: pairs.push([3, 2]); break;
    case 10: {
      const center = 0.25 * (z00 + z10 + z11 + z01);
      if (center >= level) { pairs.push([3, 0], [1, 2]); }
      else { pairs.push([3, 2], [0, 1]); }
      break;
    }
    default: break;
  }
  return pairs.map(([eA, eB]) => [edgePt(eA), edgePt(eB)]);
}

function buildScene(rawData, opts) {
  if (!rawData || typeof rawData !== "object") {
    return { valid: false, message: "No surface data provided." };
  }

  const xValuesRaw = rawData.xValues ?? rawData.x_values;
  const yValuesRaw = rawData.yValues ?? rawData.y_values;
  const zGridRaw = rawData.zGrid ?? rawData.z_grid;

  if (!Array.isArray(xValuesRaw) || !Array.isArray(yValuesRaw) || !Array.isArray(zGridRaw)) {
    return { valid: false, message: "Surface grid arrays are missing." };
  }
  const nx = xValuesRaw.length;
  const ny = yValuesRaw.length;
  if (nx < 2 || ny < 2 || zGridRaw.length < ny) {
    return { valid: false, message: "Surface grid requires at least 2×2 points." };
  }

  const xValues = Float64Array.from(xValuesRaw, Number);
  const yValues = Float64Array.from(yValuesRaw, Number);
  let xMin = Infinity, xMax = -Infinity;
  let yMin = Infinity, yMax = -Infinity;
  for (let i = 0; i < nx; i++) {
    if (!Number.isFinite(xValues[i])) return { valid: false, message: "Invalid X grid coordinates." };
    if (xValues[i] < xMin) xMin = xValues[i];
    if (xValues[i] > xMax) xMax = xValues[i];
  }
  for (let j = 0; j < ny; j++) {
    if (!Number.isFinite(yValues[j])) return { valid: false, message: "Invalid Y grid coordinates." };
    if (yValues[j] < yMin) yMin = yValues[j];
    if (yValues[j] > yMax) yMax = yValues[j];
  }
  const xSpan = xMax - xMin || 1;
  const ySpan = yMax - yMin || 1;

  const totalVerts = nx * ny;
  const zVals = new Float64Array(totalVerts);
  const validVert = new Uint8Array(totalVerts);
  let zSurfMin = Infinity;
  let zSurfMax = -Infinity;
  let finiteCount = 0;

  for (let iy = 0; iy < ny; iy++) {
    const row = zGridRaw[iy];
    for (let ix = 0; ix < nx; ix++) {
      const idx = iy * nx + ix;
      const v = row ? row[ix] : null;
      const num = v === null || v === undefined ? NaN : Number(v);
      if (Number.isFinite(num)) {
        zVals[idx] = num;
        validVert[idx] = 1;
        finiteCount++;
        if (num < zSurfMin) zSurfMin = num;
        if (num > zSurfMax) zSurfMax = num;
      } else {
        zVals[idx] = NaN;
        validVert[idx] = 0;
      }
    }
  }

  if (finiteCount < 3) {
    return { valid: false, message: "Insufficient finite Z values in surface grid." };
  }

  const isFlatSurface = Math.abs(zSurfMax - zSurfMin) < 1e-12;
  const zColorSpan = isFlatSurface ? Math.max(Math.abs(zSurfMin) * 0.2, 1.0) : zSurfMax - zSurfMin;

  // Normalize design points
  const rawDesignPts = rawData.designPoints ?? rawData.design_points ?? [];
  const designPtsClean = [];
  let zAllMin = zSurfMin;
  let zAllMax = zSurfMax;

  if (Array.isArray(rawDesignPts)) {
    for (let i = 0; i < rawDesignPts.length; i++) {
      const p = rawDesignPts[i];
      if (!p) continue;
      const px = Number(p.x);
      const py = Number(p.y);
      const zAct = Number(p.z_actual ?? p.zActual ?? p.z);
      if (!Number.isFinite(px) || !Number.isFinite(py) || !Number.isFinite(zAct)) continue;
      let zPred = Number(p.z_predicted ?? p.zPredicted);
      if (!Number.isFinite(zPred)) {
        zPred = bilinearSampleZ(xValuesRaw, yValuesRaw, zGridRaw, px, py);
        if (!Number.isFinite(zPred)) zPred = zAct;
      }
      const above = p.above_surface !== undefined && p.above_surface !== null
        ? Boolean(p.above_surface)
        : zAct >= zPred - 1e-9;
      if (opts.showDesignPoints) {
        if (zAct < zAllMin) zAllMin = zAct;
        if (zAct > zAllMax) zAllMax = zAct;
      }
      designPtsClean.push({
        x: px,
        y: py,
        zActual: zAct,
        zPredicted: zPred,
        residual: zAct - zPred,
        above,
        stdOrder: p.std_order ?? p.stdOrder ?? i + 1,
      });
    }
  }

  const zDataSpan = Math.abs(zAllMax - zAllMin) > 1e-12
    ? zAllMax - zAllMin
    : Math.max(Math.abs(zSurfMin) * 0.2, 1.0);

  // Classic Design-Expert projected contour floor at z = zMin - 0.08 * zSpan
  const zFloorVal = zAllMin - 0.08 * zDataSpan;
  const zTopVal = zAllMax + 0.05 * zDataSpan;
  const zBoxSpan = zTopVal - zFloorVal || 1;

  const mapX = (x) => ((x - xMin) / xSpan) * 2 - 1;
  const mapY = (y) => ((y - yMin) / ySpan) * 2 - 1;
  const mapZ = (z) => Z_MIN_W + ((z - zFloorVal) / zBoxSpan) * Z_SPAN_W;
  const unmapX = (wx) => xMin + ((wx + 1) * 0.5) * xSpan;
  const unmapY = (wy) => yMin + ((wy + 1) * 0.5) * ySpan;
  const unmapZ = (wz) => zFloorVal + ((wz - Z_MIN_W) / Z_SPAN_W) * zBoxSpan;

  const xW = new Float32Array(nx);
  const yW = new Float32Array(ny);
  for (let i = 0; i < nx; i++) xW[i] = mapX(xValues[i]);
  for (let j = 0; j < ny; j++) yW[j] = mapY(yValues[j]);

  const zW = new Float32Array(totalVerts);
  const zNorm = new Float32Array(totalVerts);
  for (let i = 0; i < totalVerts; i++) {
    if (validVert[i]) {
      zW[i] = mapZ(zVals[i]);
      zNorm[i] = isFlatSurface ? 0.5 : Math.max(0, Math.min(1, (zVals[i] - zSurfMin) / zColorSpan));
    } else {
      zW[i] = Z_MIN_W;
      zNorm[i] = 0;
    }
  }

  // Smooth per-vertex normals via central differences on zGrid
  const normals = new Float32Array(totalVerts * 3);
  for (let iy = 0; iy < ny; iy++) {
    for (let ix = 0; ix < nx; ix++) {
      const idx = iy * nx + ix;
      if (!validVert[idx]) {
        normals[idx * 3 + 2] = 1;
        continue;
      }
      const ixL = ix > 0 && validVert[iy * nx + (ix - 1)] ? ix - 1 : ix;
      const ixR = ix < nx - 1 && validVert[iy * nx + (ix + 1)] ? ix + 1 : ix;
      const iyD = iy > 0 && validVert[(iy - 1) * nx + ix] ? iy - 1 : iy;
      const iyU = iy < ny - 1 && validVert[(iy + 1) * nx + ix] ? iy + 1 : iy;

      const dx = xW[ixR] - xW[ixL];
      const dzX = zW[iy * nx + ixR] - zW[iy * nx + ixL];
      const dy = yW[iyU] - yW[iyD];
      const dzY = zW[iyU * nx + ix] - zW[iyD * nx + ix];

      let nrm;
      if (Math.abs(dx) < 1e-9 || Math.abs(dy) < 1e-9) {
        nrm = [0, 0, 1];
      } else {
        // cross((dx, 0, dzX), (0, dy, dzY)) = (-dzX * dy, -dx * dzY, dx * dy)
        const nxv = -dzX * dy;
        const nyv = -dx * dzY;
        const nzv = dx * dy;
        nrm = normalize3(nxv, nyv, nzv);
        if (nrm[2] < 0) nrm = [-nrm[0], -nrm[1], -nrm[2]];
      }
      normals[idx * 3] = nrm[0];
      normals[idx * 3 + 1] = nrm[1];
      normals[idx * 3 + 2] = nrm[2];
    }
  }

  // Interleaved WebGL2 buffers: [x, y, z, nx, ny, nz, zNorm, u, v] (9 floats per vertex)
  const stride = 9;
  const surfaceVerts = new Float32Array(totalVerts * stride);
  const floorVerts = new Float32Array(totalVerts * stride);
  for (let iy = 0; iy < ny; iy++) {
    for (let ix = 0; ix < nx; ix++) {
      const idx = iy * nx + ix;
      const o = idx * stride;
      const vx = xW[ix];
      const vy = yW[iy];
      const vz = zW[idx];
      const zn = zNorm[idx];

      surfaceVerts[o] = vx;
      surfaceVerts[o + 1] = vy;
      surfaceVerts[o + 2] = vz;
      surfaceVerts[o + 3] = normals[idx * 3];
      surfaceVerts[o + 4] = normals[idx * 3 + 1];
      surfaceVerts[o + 5] = normals[idx * 3 + 2];
      surfaceVerts[o + 6] = zn;
      surfaceVerts[o + 7] = ix;
      surfaceVerts[o + 8] = iy;

      floorVerts[o] = vx;
      floorVerts[o + 1] = vy;
      floorVerts[o + 2] = Z_MIN_W;
      floorVerts[o + 3] = 0;
      floorVerts[o + 4] = 0;
      floorVerts[o + 5] = 1;
      floorVerts[o + 6] = zn;
      floorVerts[o + 7] = ix;
      floorVerts[o + 8] = iy;
    }
  }

  // Build index buffer & cell list (for both Canvas2D painter's algorithm & raycasting)
  const nLevels = Math.max(4, Math.min(24, Number(opts.nContourLevels) || 10));
  const isoLevelsNorm = [];
  for (let k = 1; k < nLevels; k++) isoLevelsNorm.push(k / nLevels);

  const indicesList = [];
  const cells = [];

  for (let iy = 0; iy < ny - 1; iy++) {
    for (let ix = 0; ix < nx - 1; ix++) {
      const i00 = iy * nx + ix;
      const i10 = i00 + 1;
      const i01 = (iy + 1) * nx + ix;
      const i11 = i01 + 1;
      const v00 = validVert[i00];
      const v10 = validVert[i10];
      const v01 = validVert[i01];
      const v11 = validVert[i11];
      const sumV = v00 + v10 + v01 + v11;
      if (sumV < 3) continue;

      if (sumV === 4) {
        indicesList.push(i00, i10, i11, i00, i11, i01);

        const zn00 = zNorm[i00], zn10 = zNorm[i10], zn11 = zNorm[i11], zn01 = zNorm[i01];
        const avgNorm = normalize3(
          normals[i00 * 3] + normals[i10 * 3] + normals[i11 * 3] + normals[i01 * 3],
          normals[i00 * 3 + 1] + normals[i10 * 3 + 1] + normals[i11 * 3 + 1] + normals[i01 * 3 + 1],
          normals[i00 * 3 + 2] + normals[i10 * 3 + 2] + normals[i11 * 3 + 2] + normals[i01 * 3 + 2]
        );
        const zMinCell = Math.min(zn00, zn10, zn11, zn01);
        const zMaxCell = Math.max(zn00, zn10, zn11, zn01);

        // Precompute Marching Squares isoline segments in world space for Canvas2D fallback
        let isoSegs3D = null;
        let isoSegsFloor = null;
        if (!isFlatSurface && zMaxCell > zMinCell) {
          for (let li = 0; li < isoLevelsNorm.length; li++) {
            const lvl = isoLevelsNorm[li];
            if (lvl <= zMinCell || lvl >= zMaxCell) continue;
            const segsUV = marchingSquaresCell(zn00, zn10, zn11, zn01, lvl);
            if (!segsUV) continue;
            if (!isoSegs3D) {
              isoSegs3D = [];
              isoSegsFloor = [];
            }
            const x0 = xW[ix], x1 = xW[ix + 1];
            const y0 = yW[iy], y1 = yW[iy + 1];
            const wz00 = zW[i00], wz10 = zW[i10], wz11 = zW[i11], wz01 = zW[i01];
            for (let s = 0; s < segsUV.length; s++) {
              const [[uA, vA], [uB, vB]] = segsUV[s];
              const ax = x0 + (x1 - x0) * uA;
              const ay = y0 + (y1 - y0) * vA;
              const az = (1 - uA) * (1 - vA) * wz00 + uA * (1 - vA) * wz10 + uA * vA * wz11 + (1 - uA) * vA * wz01;
              const bx = x0 + (x1 - x0) * uB;
              const by = y0 + (y1 - y0) * vB;
              const bz = (1 - uB) * (1 - vB) * wz00 + uB * (1 - vB) * wz10 + uB * vB * wz11 + (1 - uB) * vB * wz01;
              isoSegs3D.push([ax, ay, az, bx, by, bz]);
              isoSegsFloor.push([ax, ay, Z_MIN_W, bx, by, Z_MIN_W]);
            }
          }
        }

        cells.push({
          ix,
          iy,
          verts: [
            [xW[ix], yW[iy], zW[i00]],
            [xW[ix + 1], yW[iy], zW[i10]],
            [xW[ix + 1], yW[iy + 1], zW[i11]],
            [xW[ix], yW[iy + 1], zW[i01]],
          ],
          cx: 0.5 * (xW[ix] + xW[ix + 1]),
          cy: 0.5 * (yW[iy] + yW[iy + 1]),
          cz: 0.25 * (zW[i00] + zW[i10] + zW[i11] + zW[i01]),
          zNormAvg: 0.25 * (zn00 + zn10 + zn11 + zn01),
          normal: avgNorm,
          isoSegs3D,
          isoSegsFloor,
        });
      } else {
        // 3 valid vertices -> single triangle
        const triIdx = [];
        if (v00) triIdx.push(i00);
        if (v10) triIdx.push(i10);
        if (v11) triIdx.push(i11);
        if (v01) triIdx.push(i01);
        indicesList.push(triIdx[0], triIdx[1], triIdx[2]);
        const pts = triIdx.map((idx) => [xW[idx % nx], yW[Math.floor(idx / nx)], zW[idx]]);
        const avgNorm = normalize3(
          normals[triIdx[0] * 3] + normals[triIdx[1] * 3] + normals[triIdx[2] * 3],
          normals[triIdx[0] * 3 + 1] + normals[triIdx[1] * 3 + 1] + normals[triIdx[2] * 3 + 1],
          normals[triIdx[0] * 3 + 2] + normals[triIdx[1] * 3 + 2] + normals[triIdx[2] * 3 + 2]
        );
        cells.push({
          ix,
          iy,
          verts: pts,
          cx: (pts[0][0] + pts[1][0] + pts[2][0]) / 3,
          cy: (pts[0][1] + pts[1][1] + pts[2][1]) / 3,
          cz: (pts[0][2] + pts[1][2] + pts[2][2]) / 3,
          zNormAvg: (zNorm[triIdx[0]] + zNorm[triIdx[1]] + zNorm[triIdx[2]]) / 3,
          normal: avgNorm,
          isoSegs3D: null,
          isoSegsFloor: null,
        });
      }
    }
  }

  const indices = new Uint32Array(indicesList);

  // Map design points into world space
  const designPoints = designPtsClean.map((p) => ({
    ...p,
    xW: mapX(p.x),
    yW: mapY(p.y),
    zActualW: mapZ(p.zActual),
    zPredW: mapZ(p.zPredicted),
  }));

  // Nice axis ticks
  const xTickInfo = generateNiceTicks(xMin, xMax, 5);
  const yTickInfo = generateNiceTicks(yMin, yMax, 5);
  const zTickInfo = generateNiceTicks(zAllMin, zAllMax, 5);
  const cbarTickInfo = isFlatSurface
    ? { ticks: [zSurfMin], step: 1 }
    : generateNiceTicks(zSurfMin, zSurfMax, 6);

  const xLabel = rawData.xLabel
    ?? formatAxisTitle(rawData.factor_x_name, rawData.factor_x_units, "Factor X");
  const yLabel = rawData.yLabel
    ?? formatAxisTitle(rawData.factor_y_name, rawData.factor_y_units, "Factor Y");
  const zLabel = rawData.zLabel
    ?? formatAxisTitle(rawData.response_name, rawData.response_units, "Response");

  const wireStepX = Math.max(1, Math.round((nx - 1) / 18));
  const wireStepY = Math.max(1, Math.round((ny - 1) / 18));

  return {
    valid: true,
    nx,
    ny,
    xMin,
    xMax,
    yMin,
    yMax,
    zSurfMin,
    zSurfMax,
    zAllMin,
    zAllMax,
    zFloorVal,
    zTopVal,
    isFlatSurface,
    xLabel,
    yLabel,
    zLabel,
    xW,
    yW,
    zW,
    zNorm,
    surfaceVerts,
    floorVerts,
    indices,
    cells,
    designPoints,
    xTicks: xTickInfo.ticks.map((v) => ({ value: v, w: mapX(v), text: formatNumber(v, xTickInfo.step) })),
    yTicks: yTickInfo.ticks.map((v) => ({ value: v, w: mapY(v), text: formatNumber(v, yTickInfo.step) })),
    zTicks: zTickInfo.ticks
      .filter((v) => v >= zFloorVal - 1e-9 && v <= zTopVal + 1e-9)
      .map((v) => ({ value: v, w: mapZ(v), text: formatNumber(v, zTickInfo.step) })),
    cbarTicks: cbarTickInfo.ticks.map((v) => ({
      value: v,
      t: isFlatSurface ? 0.5 : Math.max(0, Math.min(1, (v - zSurfMin) / zColorSpan)),
      text: formatNumber(v, cbarTickInfo.step),
    })),
    xStep: xTickInfo.step,
    yStep: yTickInfo.step,
    zStep: zTickInfo.step,
    wireStep: [wireStepX, wireStepY],
    nContourLevels: nLevels,
    mapX,
    mapY,
    mapZ,
    unmapX,
    unmapY,
    unmapZ,
  };
}

// ---------------------------------------------------------------------------
// Fast Ray-Surface & Design-Point Picking (Shared across WebGL2 & Canvas2D)
// ---------------------------------------------------------------------------

function unprojectNDC(ndcX, ndcY, ndcZ, invMvp) {
  const x = invMvp[0] * ndcX + invMvp[4] * ndcY + invMvp[8] * ndcZ + invMvp[12];
  const y = invMvp[1] * ndcX + invMvp[5] * ndcY + invMvp[9] * ndcZ + invMvp[13];
  const z = invMvp[2] * ndcX + invMvp[6] * ndcY + invMvp[10] * ndcZ + invMvp[14];
  const w = invMvp[3] * ndcX + invMvp[7] * ndcY + invMvp[11] * ndcZ + invMvp[15];
  if (Math.abs(w) < 1e-10) return null;
  const iw = 1 / w;
  return [x * iw, y * iw, z * iw];
}

function rayHitsAABB(orig, dir, minB, maxB) {
  let tmin = -Infinity;
  let tmax = Infinity;
  for (let i = 0; i < 3; i++) {
    if (Math.abs(dir[i]) < 1e-9) {
      if (orig[i] < minB[i] || orig[i] > maxB[i]) return false;
    } else {
      const invD = 1 / dir[i];
      let t1 = (minB[i] - orig[i]) * invD;
      let t2 = (maxB[i] - orig[i]) * invD;
      if (t1 > t2) { const tmp = t1; t1 = t2; t2 = tmp; }
      if (t1 > tmin) tmin = t1;
      if (t2 < tmax) tmax = t2;
      if (tmin > tmax) return false;
    }
  }
  return tmax >= 0;
}

function rayTriangleHit(orig, dir, v0, v1, v2) {
  const e1x = v1[0] - v0[0], e1y = v1[1] - v0[1], e1z = v1[2] - v0[2];
  const e2x = v2[0] - v0[0], e2y = v2[1] - v0[1], e2z = v2[2] - v0[2];
  const hx = dir[1] * e2z - dir[2] * e2y;
  const hy = dir[2] * e2x - dir[0] * e2z;
  const hz = dir[0] * e2y - dir[1] * e2x;
  const a = e1x * hx + e1y * hy + e1z * hz;
  if (Math.abs(a) < 1e-8) return -1;
  const f = 1 / a;
  const sx = orig[0] - v0[0], sy = orig[1] - v0[1], sz = orig[2] - v0[2];
  const u = f * (sx * hx + sy * hy + sz * hz);
  if (u < 0 || u > 1) return -1;
  const qx = sy * e1z - sz * e1y;
  const qy = sz * e1x - sx * e1z;
  const qz = sx * e1y - sy * e1x;
  const v = f * (dir[0] * qx + dir[1] * qy + dir[2] * qz);
  if (v < 0 || u + v > 1) return -1;
  const t = f * (e2x * qx + e2y * qy + e2z * qz);
  return t > 1e-5 ? t : -1;
}

function pickHoverTarget(px, py, scene, cam, opts) {
  if (!scene || !scene.valid || !cam.invMvp) return null;

  // 1. Check design points first (within 13px screen radius)
  if (opts.showDesignPoints && scene.designPoints.length > 0) {
    let bestPt = null;
    let bestDistSq = 13 * 13;
    let bestDepth = -Infinity;
    for (let i = 0; i < scene.designPoints.length; i++) {
      const dp = scene.designPoints[i];
      const sp = projectPoint(dp.xW, dp.yW, dp.zActualW, cam.mvp, cam.width, cam.height);
      if (!sp.visible) continue;
      const dx = sp.x - px;
      const dy = sp.y - py;
      const d2 = dx * dx + dy * dy;
      const vz = viewDepth(dp.xW, dp.yW, dp.zActualW, cam.view);
      if (d2 < bestDistSq || (Math.abs(d2 - bestDistSq) < 12 && vz > bestDepth)) {
        bestDistSq = d2;
        bestDepth = vz;
        bestPt = { kind: "point", point: dp, screenX: sp.x, screenY: sp.y };
      }
    }
    if (bestPt) return bestPt;
  }

  // 2. Raycast against 3D surface mesh
  const ndcX = (2 * px) / cam.width - 1;
  const ndcY = 1 - (2 * py) / cam.height;
  const pNear = unprojectNDC(ndcX, ndcY, -1, cam.invMvp);
  const pFar = unprojectNDC(ndcX, ndcY, 1, cam.invMvp);
  if (!pNear || !pFar) return null;
  const rayDir = normalize3(pFar[0] - pNear[0], pFar[1] - pNear[1], pFar[2] - pNear[2]);

  if (!rayHitsAABB(pNear, rayDir, [-1.02, -1.02, Z_MIN_W - 0.02], [1.02, 1.02, Z_MAX_W + 0.02])) {
    return null;
  }

  let bestT = Infinity;
  const cells = scene.cells;
  for (let i = 0; i < cells.length; i++) {
    const v = cells[i].verts;
    const t1 = rayTriangleHit(pNear, rayDir, v[0], v[1], v[2]);
    if (t1 > 0 && t1 < bestT) bestT = t1;
    if (v.length === 4) {
      const t2 = rayTriangleHit(pNear, rayDir, v[0], v[2], v[3]);
      if (t2 > 0 && t2 < bestT) bestT = t2;
    }
  }

  if (!Number.isFinite(bestT)) return null;
  const wx = pNear[0] + rayDir[0] * bestT;
  const wy = pNear[1] + rayDir[1] * bestT;
  const wz = pNear[2] + rayDir[2] * bestT;
  const x = scene.unmapX(wx);
  const y = scene.unmapY(wy);
  const z = scene.unmapZ(wz);
  const zNorm = scene.isFlatSurface
    ? 0.5
    : Math.max(0, Math.min(1, (z - scene.zSurfMin) / (scene.zSurfMax - scene.zSurfMin || 1)));
  return {
    kind: "surface",
    wx,
    wy,
    wz,
    x,
    y,
    z,
    zNorm,
  };
}

// ---------------------------------------------------------------------------
// WebGL2 Backend (Primary Hardware / SwiftShader Renderer)
// ---------------------------------------------------------------------------

const SURFACE_VS = `#version 300 es
precision highp float;
layout(location = 0) in vec3 aPos;
layout(location = 1) in vec3 aNormal;
layout(location = 2) in float aZNorm;
layout(location = 3) in vec2 aGridUV;

uniform mat4 uMVP;

out vec3 vWorldPos;
out vec3 vNormal;
out float vZNorm;
out vec2 vGridUV;

void main() {
  vWorldPos = aPos;
  vNormal = aNormal;
  vZNorm = aZNorm;
  vGridUV = aGridUV;
  gl_Position = uMVP * vec4(aPos, 1.0);
}
`;

const SURFACE_FS = `#version 300 es
precision highp float;

in vec3 vWorldPos;
in vec3 vNormal;
in float vZNorm;
in vec2 vGridUV;

uniform sampler2D uColormap;
uniform vec3 uCameraPos;
uniform vec3 uKeyLightDir;
uniform vec3 uFillLightDir;
uniform float uIsFloor;
uniform float uShowWireframe;
uniform float uShowIsolines;
uniform float uContourLevels;
uniform vec2 uWireStep;
uniform vec3 uWireColor;
uniform vec3 uIsoColor;

out vec4 fragColor;

void main() {
  float zn = clamp(vZNorm, 0.0, 1.0);
  vec3 baseColor = texture(uColormap, vec2(zn, 0.5)).rgb;

  // Anti-aliased procedural contour isolines via screen-space derivatives
  float isoAlpha = 0.0;
  if (uShowIsolines > 0.5 && uContourLevels > 1.0) {
    float zScaled = zn * uContourLevels;
    float fw = max(fwidth(zScaled), 0.0008);
    float dist = abs(fract(zScaled - 0.5) - 0.5) / fw;
    // Suppress line right at extreme 0.0 / 1.0 edges
    float edgeFade = smoothstep(0.015, 0.06, zn) * smoothstep(0.015, 0.06, 1.0 - zn);
    isoAlpha = (1.0 - smoothstep(0.45, 1.35, dist)) * edgeFade;
  }

  if (uIsFloor > 0.5) {
    // Projected 2D contour floor: crisp flat map with clear contour isolines
    vec3 col = mix(baseColor, vec3(0.96, 0.97, 0.99), 0.08);
    col = mix(col, uIsoColor, isoAlpha * 0.48);
    float alpha = 0.90;
    fragColor = vec4(col * alpha, alpha);
    return;
  }

  // Sculptural two-sided Blinn-Phong lighting
  vec3 N = normalize(vNormal);
  bool front = gl_FrontFacing;
  if (!front) N = -N;
  vec3 V = normalize(uCameraPos - vWorldPos);
  vec3 L1 = normalize(uKeyLightDir);
  vec3 L2 = normalize(uFillLightDir);

  float diff1 = max(dot(N, L1), 0.0);
  float diff2 = max(dot(N, L2), 0.0);
  vec3 H1 = normalize(L1 + V);
  float spec = pow(max(dot(N, H1), 0.0), 44.0);

  float shade = 0.56 + 0.38 * diff1 + 0.14 * diff2;
  if (!front) shade *= 0.84;

  vec3 lit = baseColor * shade + vec3(1.0) * (spec * (front ? 0.19 : 0.07));
  lit = clamp(lit, 0.0, 1.0);

  // Subtle procedural anti-aliased surface wireframe mesh
  if (uShowWireframe > 0.5) {
    vec2 scaledUV = vGridUV / max(uWireStep, vec2(1.0));
    vec2 gridDist = abs(fract(scaledUV - 0.5) - 0.5) / max(fwidth(scaledUV), vec2(0.0008));
    float wireDist = min(gridDist.x, gridDist.y);
    float wireAlpha = (1.0 - smoothstep(0.35, 1.25, wireDist)) * 0.18;
    lit = mix(lit, uWireColor, wireAlpha);
  }

  // Crisp subtle contour isolines over the 3D surface
  lit = mix(lit, uIsoColor, isoAlpha * 0.34);

  fragColor = vec4(lit, 1.0);
}
`;

const LINE_VS = `#version 300 es
precision highp float;
layout(location = 0) in vec3 aPos;
layout(location = 1) in vec4 aColor;

uniform mat4 uMVP;
out vec4 vColor;

void main() {
  vColor = aColor;
  gl_Position = uMVP * vec4(aPos, 1.0);
}
`;

const LINE_FS = `#version 300 es
precision highp float;
in vec4 vColor;
out vec4 fragColor;

void main() {
  fragColor = vec4(vColor.rgb * vColor.a, vColor.a);
}
`;

const SPHERE_VS = `#version 300 es
precision highp float;
layout(location = 0) in vec3 aUnitPos;

uniform mat4 uMVP;
uniform vec3 uCenter;
uniform float uRadius;

out vec3 vNormal;
out vec3 vWorldPos;

void main() {
  vNormal = aUnitPos;
  vWorldPos = uCenter + aUnitPos * uRadius;
  gl_Position = uMVP * vec4(vWorldPos, 1.0);
}
`;

const SPHERE_FS = `#version 300 es
precision highp float;
in vec3 vNormal;
in vec3 vWorldPos;

uniform vec3 uCameraPos;
uniform vec3 uKeyLightDir;
uniform vec3 uBaseColor;
uniform float uAlpha;
uniform float uGhostMode;

out vec4 fragColor;

void main() {
  vec3 N = normalize(vNormal);
  vec3 V = normalize(uCameraPos - vWorldPos);
  float ndotv = max(dot(N, V), 0.0);

  if (uGhostMode > 0.5) {
    // Hollow rose-pink silhouette for spheres occluded underneath the surface
    float rim = smoothstep(0.58, 0.15, ndotv);
    float a = uAlpha * (0.28 + 0.72 * rim);
    vec3 col = mix(uBaseColor, vec3(1.0, 0.88, 0.94), 0.25);
    fragColor = vec4(col * a, a);
    return;
  }

  vec3 L = normalize(uKeyLightDir);
  float diff = max(dot(N, L), 0.0);
  vec3 H = normalize(L + V);
  float spec = pow(max(dot(N, H), 0.0), 56.0);
  float rimDark = mix(0.72, 1.0, smoothstep(0.0, 0.45, ndotv));

  vec3 lit = uBaseColor * (0.46 + 0.58 * diff) * rimDark + vec3(1.0) * (spec * 0.48);
  lit = clamp(lit, 0.0, 1.0);
  fragColor = vec4(lit * uAlpha, uAlpha);
}
`;

function compileShader(gl, type, src) {
  const sh = gl.createShader(type);
  if (!sh) return null;
  gl.shaderSource(sh, src);
  gl.compileShader(sh);
  if (!gl.getShaderParameter(sh, gl.COMPILE_STATUS)) {
    gl.deleteShader(sh);
    return null;
  }
  return sh;
}

function linkProgram(gl, vsSrc, fsSrc) {
  const vs = compileShader(gl, gl.VERTEX_SHADER, vsSrc);
  const fs = compileShader(gl, gl.FRAGMENT_SHADER, fsSrc);
  if (!vs || !fs) {
    if (vs) gl.deleteShader(vs);
    if (fs) gl.deleteShader(fs);
    return null;
  }
  const prog = gl.createProgram();
  gl.attachShader(prog, vs);
  gl.attachShader(prog, fs);
  gl.linkProgram(prog);
  gl.deleteShader(vs);
  gl.deleteShader(fs);
  if (!gl.getProgramParameter(prog, gl.LINK_STATUS)) {
    gl.deleteProgram(prog);
    return null;
  }
  return prog;
}

function buildUnitSphereMesh(latBands = 14, lonBands = 20) {
  const verts = [];
  const indices = [];
  for (let lat = 0; lat <= latBands; lat++) {
    const theta = (lat * Math.PI) / latBands;
    const sinT = Math.sin(theta);
    const cosT = Math.cos(theta);
    for (let lon = 0; lon <= lonBands; lon++) {
      const phi = (lon * 2 * Math.PI) / lonBands;
      verts.push(Math.cos(phi) * sinT, Math.sin(phi) * sinT, cosT);
    }
  }
  for (let lat = 0; lat < latBands; lat++) {
    for (let lon = 0; lon < lonBands; lon++) {
      const a = lat * (lonBands + 1) + lon;
      const b = a + lonBands + 1;
      indices.push(a, b, a + 1, b, b + 1, a + 1);
    }
  }
  return {
    vertices: new Float32Array(verts),
    indices: new Uint16Array(indices),
  };
}

function pushColoredSeg(arr, x0, y0, z0, x1, y1, z1, rgba) {
  arr.push(x0, y0, z0, rgba[0], rgba[1], rgba[2], rgba[3]);
  arr.push(x1, y1, z1, rgba[0], rgba[1], rgba[2], rgba[3]);
}

function pushColoredQuad(arr, p0, p1, p2, p3, rgba) {
  const c0 = rgba[0], c1 = rgba[1], c2 = rgba[2], c3 = rgba[3];
  arr.push(
    p0[0], p0[1], p0[2], c0, c1, c2, c3,
    p1[0], p1[1], p1[2], c0, c1, c2, c3,
    p2[0], p2[1], p2[2], c0, c1, c2, c3,
    p0[0], p0[1], p0[2], c0, c1, c2, c3,
    p2[0], p2[1], p2[2], c0, c1, c2, c3,
    p3[0], p3[1], p3[2], c0, c1, c2, c3
  );
}

function createWebGL2Backend(canvas) {
  let gl = null;
  try {
    gl = canvas.getContext("webgl2", {
      antialias: true,
      alpha: true,
      depth: true,
      premultipliedAlpha: true,
      preserveDrawingBuffer: true,
      powerPreference: "high-performance",
    });
  } catch {
    gl = null;
  }
  if (!gl || gl.isContextLost()) return null;

  const surfaceProg = linkProgram(gl, SURFACE_VS, SURFACE_FS);
  const lineProg = linkProgram(gl, LINE_VS, LINE_FS);
  const sphereProg = linkProgram(gl, SPHERE_VS, SPHERE_FS);
  if (!surfaceProg || !lineProg || !sphereProg) {
    if (surfaceProg) gl.deleteProgram(surfaceProg);
    if (lineProg) gl.deleteProgram(lineProg);
    if (sphereProg) gl.deleteProgram(sphereProg);
    try {
      gl.getExtension("WEBGL_lose_context")?.loseContext();
    } catch {
      // ignore if extension unavailable
    }
    canvas.width = 0;
    canvas.height = 0;
    return null;
  }

  const surfLoc = {
    uMVP: gl.getUniformLocation(surfaceProg, "uMVP"),
    uColormap: gl.getUniformLocation(surfaceProg, "uColormap"),
    uCameraPos: gl.getUniformLocation(surfaceProg, "uCameraPos"),
    uKeyLightDir: gl.getUniformLocation(surfaceProg, "uKeyLightDir"),
    uFillLightDir: gl.getUniformLocation(surfaceProg, "uFillLightDir"),
    uIsFloor: gl.getUniformLocation(surfaceProg, "uIsFloor"),
    uShowWireframe: gl.getUniformLocation(surfaceProg, "uShowWireframe"),
    uShowIsolines: gl.getUniformLocation(surfaceProg, "uShowIsolines"),
    uContourLevels: gl.getUniformLocation(surfaceProg, "uContourLevels"),
    uWireStep: gl.getUniformLocation(surfaceProg, "uWireStep"),
    uWireColor: gl.getUniformLocation(surfaceProg, "uWireColor"),
    uIsoColor: gl.getUniformLocation(surfaceProg, "uIsoColor"),
  };

  const lineLoc = {
    uMVP: gl.getUniformLocation(lineProg, "uMVP"),
  };

  const sphereLoc = {
    uMVP: gl.getUniformLocation(sphereProg, "uMVP"),
    uCenter: gl.getUniformLocation(sphereProg, "uCenter"),
    uRadius: gl.getUniformLocation(sphereProg, "uRadius"),
    uCameraPos: gl.getUniformLocation(sphereProg, "uCameraPos"),
    uKeyLightDir: gl.getUniformLocation(sphereProg, "uKeyLightDir"),
    uBaseColor: gl.getUniformLocation(sphereProg, "uBaseColor"),
    uAlpha: gl.getUniformLocation(sphereProg, "uAlpha"),
    uGhostMode: gl.getUniformLocation(sphereProg, "uGhostMode"),
  };

  // Colormap 256x1 RGBA texture
  const cmapTex = gl.createTexture();
  gl.bindTexture(gl.TEXTURE_2D, cmapTex);
  gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MIN_FILTER, gl.LINEAR);
  gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MAG_FILTER, gl.LINEAR);
  gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_S, gl.CLAMP_TO_EDGE);
  gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_T, gl.CLAMP_TO_EDGE);

  // Surface VAO & VBOs
  const surfaceVAO = gl.createVertexArray();
  const surfaceVBO = gl.createBuffer();
  const surfaceEBO = gl.createBuffer();
  const strideBytes = 9 * 4;

  gl.bindVertexArray(surfaceVAO);
  gl.bindBuffer(gl.ARRAY_BUFFER, surfaceVBO);
  gl.enableVertexAttribArray(0);
  gl.vertexAttribPointer(0, 3, gl.FLOAT, false, strideBytes, 0);
  gl.enableVertexAttribArray(1);
  gl.vertexAttribPointer(1, 3, gl.FLOAT, false, strideBytes, 3 * 4);
  gl.enableVertexAttribArray(2);
  gl.vertexAttribPointer(2, 1, gl.FLOAT, false, strideBytes, 6 * 4);
  gl.enableVertexAttribArray(3);
  gl.vertexAttribPointer(3, 2, gl.FLOAT, false, strideBytes, 7 * 4);
  gl.bindBuffer(gl.ELEMENT_ARRAY_BUFFER, surfaceEBO);

  // Floor VAO & VBO (shares surfaceEBO)
  const floorVAO = gl.createVertexArray();
  const floorVBO = gl.createBuffer();
  gl.bindVertexArray(floorVAO);
  gl.bindBuffer(gl.ARRAY_BUFFER, floorVBO);
  gl.enableVertexAttribArray(0);
  gl.vertexAttribPointer(0, 3, gl.FLOAT, false, strideBytes, 0);
  gl.enableVertexAttribArray(1);
  gl.vertexAttribPointer(1, 3, gl.FLOAT, false, strideBytes, 3 * 4);
  gl.enableVertexAttribArray(2);
  gl.vertexAttribPointer(2, 1, gl.FLOAT, false, strideBytes, 6 * 4);
  gl.enableVertexAttribArray(3);
  gl.vertexAttribPointer(3, 2, gl.FLOAT, false, strideBytes, 7 * 4);
  gl.bindBuffer(gl.ELEMENT_ARRAY_BUFFER, surfaceEBO);

  // Dynamic lines / walls VAO
  const lineVAO = gl.createVertexArray();
  const lineVBO = gl.createBuffer();
  gl.bindVertexArray(lineVAO);
  gl.bindBuffer(gl.ARRAY_BUFFER, lineVBO);
  gl.enableVertexAttribArray(0);
  gl.vertexAttribPointer(0, 3, gl.FLOAT, false, 7 * 4, 0);
  gl.enableVertexAttribArray(1);
  gl.vertexAttribPointer(1, 4, gl.FLOAT, false, 7 * 4, 3 * 4);

  // Unit UV-sphere VAO
  const unitSphere = buildUnitSphereMesh(14, 20);
  const sphereVAO = gl.createVertexArray();
  const sphereVBO = gl.createBuffer();
  const sphereEBO = gl.createBuffer();
  gl.bindVertexArray(sphereVAO);
  gl.bindBuffer(gl.ARRAY_BUFFER, sphereVBO);
  gl.bufferData(gl.ARRAY_BUFFER, unitSphere.vertices, gl.STATIC_DRAW);
  gl.enableVertexAttribArray(0);
  gl.vertexAttribPointer(0, 3, gl.FLOAT, false, 0, 0);
  gl.bindBuffer(gl.ELEMENT_ARRAY_BUFFER, sphereEBO);
  gl.bufferData(gl.ELEMENT_ARRAY_BUFFER, unitSphere.indices, gl.STATIC_DRAW);
  gl.bindVertexArray(null);

  const maxViewport = gl.getParameter(gl.MAX_VIEWPORT_DIMS) || [4096, 4096];
  const maxRenderbuffer = gl.getParameter(gl.MAX_RENDERBUFFER_SIZE) || 4096;
  const maxDim = Math.min(maxViewport[0], maxViewport[1], maxRenderbuffer, 4096);

  let indexCount = 0;

  function uploadColormap(name) {
    if (gl.isContextLost()) return;
    const lut = getColormapLUT(name);
    gl.bindTexture(gl.TEXTURE_2D, cmapTex);
    gl.texImage2D(gl.TEXTURE_2D, 0, gl.RGBA, 256, 1, 0, gl.RGBA, gl.UNSIGNED_BYTE, lut);
  }

  function uploadScene(scene) {
    if (!scene || !scene.valid || gl.isContextLost()) {
      indexCount = 0;
      return;
    }
    gl.bindBuffer(gl.ARRAY_BUFFER, surfaceVBO);
    gl.bufferData(gl.ARRAY_BUFFER, scene.surfaceVerts, gl.DYNAMIC_DRAW);
    gl.bindBuffer(gl.ARRAY_BUFFER, floorVBO);
    gl.bufferData(gl.ARRAY_BUFFER, scene.floorVerts, gl.DYNAMIC_DRAW);
    gl.bindBuffer(gl.ELEMENT_ARRAY_BUFFER, surfaceEBO);
    gl.bufferData(gl.ELEMENT_ARRAY_BUFFER, scene.indices, gl.DYNAMIC_DRAW);
    indexCount = scene.indices.length;
  }

  function render(scene, cam, opts, palette, exportSolidWhite = false) {
    if (gl.isContextLost()) return false;
    gl.viewport(0, 0, canvas.width, canvas.height);
    if (exportSolidWhite) {
      gl.clearColor(1, 1, 1, 1);
    } else {
      gl.clearColor(0, 0, 0, 0);
    }
    gl.clearDepth(1.0);
    gl.clear(gl.COLOR_BUFFER_BIT | gl.DEPTH_BUFFER_BIT);

    if (!scene || !scene.valid || indexCount === 0) return true;

    gl.enable(gl.DEPTH_TEST);
    gl.depthFunc(gl.LEQUAL);
    gl.enable(gl.BLEND);
    gl.blendFunc(gl.ONE, gl.ONE_MINUS_SRC_ALPHA);

    const { xBack, yBack, zBack } = cam;

    // 1. Subtle translucent back-wall panels (depth write off so they sit cleanly behind)
    const wallVerts = [];
    // Back X wall (x = xBack)
    pushColoredQuad(
      wallVerts,
      [xBack, -1, Z_MIN_W],
      [xBack, 1, Z_MIN_W],
      [xBack, 1, Z_MAX_W],
      [xBack, -1, Z_MAX_W],
      palette.wallFillGL
    );
    // Back Y wall (y = yBack)
    pushColoredQuad(
      wallVerts,
      [-1, yBack, Z_MIN_W],
      [1, yBack, Z_MIN_W],
      [1, yBack, Z_MAX_W],
      [-1, yBack, Z_MAX_W],
      palette.wallFillGL
    );
    // Floor/ceiling panel (only if contour floor is hidden or viewing ceiling)
    if (!opts.showFloorContours || zBack !== Z_MIN_W) {
      pushColoredQuad(
        wallVerts,
        [-1, -1, zBack],
        [1, -1, zBack],
        [1, 1, zBack],
        [-1, 1, zBack],
        palette.wallFillGL
      );
    }

    gl.useProgram(lineProg);
    gl.uniformMatrix4fv(lineLoc.uMVP, false, cam.mvp);
    gl.bindVertexArray(lineVAO);
    gl.bindBuffer(gl.ARRAY_BUFFER, lineVBO);

    gl.depthMask(false);
    gl.bufferData(gl.ARRAY_BUFFER, new Float32Array(wallVerts), gl.STREAM_DRAW);
    gl.drawArrays(gl.TRIANGLES, 0, wallVerts.length / 7);
    gl.depthMask(true);

    // 2. Back-wall gridlines & bounding box edges
    const gridVerts = [];
    const glc = palette.gridLineGL;
    const bec = palette.boxEdgeGL;

    // Gridlines on Back X wall (x = xBack)
    for (let i = 0; i < scene.yTicks.length; i++) {
      const y = scene.yTicks[i].w;
      pushColoredSeg(gridVerts, xBack, y, Z_MIN_W, xBack, y, Z_MAX_W, glc);
    }
    for (let i = 0; i < scene.zTicks.length; i++) {
      const z = scene.zTicks[i].w;
      pushColoredSeg(gridVerts, xBack, -1, z, xBack, 1, z, glc);
    }
    // Gridlines on Back Y wall (y = yBack)
    for (let i = 0; i < scene.xTicks.length; i++) {
      const x = scene.xTicks[i].w;
      pushColoredSeg(gridVerts, x, yBack, Z_MIN_W, x, yBack, Z_MAX_W, glc);
    }
    for (let i = 0; i < scene.zTicks.length; i++) {
      const z = scene.zTicks[i].w;
      pushColoredSeg(gridVerts, -1, yBack, z, 1, yBack, z, glc);
    }
    // Floor gridlines when floor contour map is off
    if (!opts.showFloorContours || zBack !== Z_MIN_W) {
      for (let i = 0; i < scene.xTicks.length; i++) {
        const x = scene.xTicks[i].w;
        pushColoredSeg(gridVerts, x, -1, zBack, x, 1, zBack, glc);
      }
      for (let i = 0; i < scene.yTicks.length; i++) {
        const y = scene.yTicks[i].w;
        pushColoredSeg(gridVerts, -1, y, zBack, 1, y, zBack, glc);
      }
    }

    // Bounding box crisp back-face & floor perimeter edges
    // Floor rectangle at Z_MIN_W
    pushColoredSeg(gridVerts, -1, -1, Z_MIN_W, 1, -1, Z_MIN_W, bec);
    pushColoredSeg(gridVerts, 1, -1, Z_MIN_W, 1, 1, Z_MIN_W, bec);
    pushColoredSeg(gridVerts, 1, 1, Z_MIN_W, -1, 1, Z_MIN_W, bec);
    pushColoredSeg(gridVerts, -1, 1, Z_MIN_W, -1, -1, Z_MIN_W, bec);
    // Vertical back edges & top back edges
    pushColoredSeg(gridVerts, xBack, yBack, Z_MIN_W, xBack, yBack, Z_MAX_W, bec);
    pushColoredSeg(gridVerts, xBack, -yBack, Z_MIN_W, xBack, -yBack, Z_MAX_W, bec);
    pushColoredSeg(gridVerts, -xBack, yBack, Z_MIN_W, -xBack, yBack, Z_MAX_W, bec);
    pushColoredSeg(gridVerts, xBack, -1, Z_MAX_W, xBack, 1, Z_MAX_W, bec);
    pushColoredSeg(gridVerts, -1, yBack, Z_MAX_W, 1, yBack, Z_MAX_W, bec);

    gl.bufferData(gl.ARRAY_BUFFER, new Float32Array(gridVerts), gl.STREAM_DRAW);
    gl.drawArrays(gl.LINES, 0, gridVerts.length / 7);

    // 3. Projected 2D Contour Floor at z = zFloorVal
    gl.useProgram(surfaceProg);
    gl.uniformMatrix4fv(surfLoc.uMVP, false, cam.mvp);
    gl.uniform3fv(surfLoc.uCameraPos, cam.eye);
    gl.uniform3fv(surfLoc.uKeyLightDir, cam.keyLightDir);
    gl.uniform3fv(surfLoc.uFillLightDir, cam.fillLightDir);
    gl.uniform1f(surfLoc.uContourLevels, scene.isFlatSurface ? 0.0 : scene.nContourLevels);
    gl.uniform2fv(surfLoc.uWireStep, scene.wireStep);
    gl.uniform3fv(surfLoc.uWireColor, palette.wireRGB);
    gl.uniform3fv(surfLoc.uIsoColor, palette.isoRGB);
    gl.activeTexture(gl.TEXTURE0);
    gl.bindTexture(gl.TEXTURE_2D, cmapTex);
    gl.uniform1i(surfLoc.uColormap, 0);

    if (opts.showFloorContours) {
      gl.enable(gl.POLYGON_OFFSET_FILL);
      gl.polygonOffset(1.0, 1.0);
      gl.uniform1f(surfLoc.uIsFloor, 1.0);
      gl.uniform1f(surfLoc.uShowWireframe, 0.0);
      gl.uniform1f(surfLoc.uShowIsolines, 1.0);
      gl.bindVertexArray(floorVAO);
      gl.drawElements(gl.TRIANGLES, indexCount, gl.UNSIGNED_INT, 0);
      gl.disable(gl.POLYGON_OFFSET_FILL);
    }

    // 4. Main Sculptural 3D Response Surface
    gl.uniform1f(surfLoc.uIsFloor, 0.0);
    gl.uniform1f(surfLoc.uShowWireframe, opts.showWireframe ? 1.0 : 0.0);
    gl.uniform1f(surfLoc.uShowIsolines, opts.showIsolines !== false ? 1.0 : 0.0);
    gl.bindVertexArray(surfaceVAO);
    gl.drawElements(gl.TRIANGLES, indexCount, gl.UNSIGNED_INT, 0);

    // 5. Design Points: Vertical Drop Stems + 3D Shaded Spheres + Occluded Ghost Pass
    if (opts.showDesignPoints && scene.designPoints.length > 0) {
      const stemVerts = [];
      for (let i = 0; i < scene.designPoints.length; i++) {
        const dp = scene.designPoints[i];
        const col = dp.above ? palette.stemAboveGL : palette.stemBelowGL;
        pushColoredSeg(stemVerts, dp.xW, dp.yW, dp.zActualW, dp.xW, dp.yW, dp.zPredW, col);
      }
      if (stemVerts.length > 0) {
        gl.useProgram(lineProg);
        gl.uniformMatrix4fv(lineLoc.uMVP, false, cam.mvp);
        gl.bindVertexArray(lineVAO);
        gl.bindBuffer(gl.ARRAY_BUFFER, lineVBO);
        gl.bufferData(gl.ARRAY_BUFFER, new Float32Array(stemVerts), gl.STREAM_DRAW);
        gl.drawArrays(gl.LINES, 0, stemVerts.length / 7);
      }

      gl.useProgram(sphereProg);
      gl.uniformMatrix4fv(sphereLoc.uMVP, false, cam.mvp);
      gl.uniform3fv(sphereLoc.uCameraPos, cam.eye);
      gl.uniform3fv(sphereLoc.uKeyLightDir, cam.keyLightDir);
      gl.bindVertexArray(sphereVAO);

      const sphereRadius = 0.044;
      const colAbove = [0.86, 0.14, 0.16]; // Vivid crimson
      const colBelow = [0.95, 0.56, 0.76]; // Pale rose-pink

      // Pass A: Visible spheres (depth test LEQUAL)
      gl.depthFunc(gl.LEQUAL);
      gl.depthMask(true);
      gl.uniform1f(sphereLoc.uAlpha, 1.0);
      gl.uniform1f(sphereLoc.uGhostMode, 0.0);
      gl.uniform1f(sphereLoc.uRadius, sphereRadius);
      for (let i = 0; i < scene.designPoints.length; i++) {
        const dp = scene.designPoints[i];
        gl.uniform3f(sphereLoc.uCenter, dp.xW, dp.yW, dp.zActualW);
        gl.uniform3fv(sphereLoc.uBaseColor, dp.above ? colAbove : colBelow);
        gl.drawElements(gl.TRIANGLES, unitSphere.indices.length, gl.UNSIGNED_SHORT, 0);
      }

      // Pass B: Occluded spheres behind surface -> subtle Design-Expert hollow rose silhouette
      gl.depthFunc(gl.GREATER);
      gl.depthMask(false);
      gl.uniform1f(sphereLoc.uAlpha, 0.58);
      gl.uniform1f(sphereLoc.uGhostMode, 1.0);
      gl.uniform1f(sphereLoc.uRadius, sphereRadius * 0.96);
      for (let i = 0; i < scene.designPoints.length; i++) {
        const dp = scene.designPoints[i];
        gl.uniform3f(sphereLoc.uCenter, dp.xW, dp.yW, dp.zActualW);
        gl.uniform3fv(sphereLoc.uBaseColor, dp.above ? [0.92, 0.36, 0.38] : [0.94, 0.48, 0.72]);
        gl.drawElements(gl.TRIANGLES, unitSphere.indices.length, gl.UNSIGNED_SHORT, 0);
      }

      gl.depthFunc(gl.LEQUAL);
      gl.depthMask(true);
    }

    gl.bindVertexArray(null);
    return true;
  }

  function isContextLost() {
    return gl.isContextLost();
  }

  function resetForPool() {
    indexCount = 0;
    if (gl.isContextLost()) return;
    gl.bindVertexArray(null);
    gl.viewport(0, 0, canvas.width, canvas.height);
    gl.clearColor(0, 0, 0, 0);
    gl.clearDepth(1.0);
    gl.clear(gl.COLOR_BUFFER_BIT | gl.DEPTH_BUFFER_BIT);
  }

  function destroy(destroyOpts = {}) {
    const loseContext = destroyOpts?.loseContext !== false;
    indexCount = 0;
    if (!gl.isContextLost()) {
      gl.bindVertexArray(null);
      gl.bindBuffer(gl.ARRAY_BUFFER, null);
      gl.bindBuffer(gl.ELEMENT_ARRAY_BUFFER, null);
      gl.bindTexture(gl.TEXTURE_2D, null);
      gl.useProgram(null);
      gl.deleteTexture(cmapTex);
      gl.deleteBuffer(surfaceVBO);
      gl.deleteBuffer(surfaceEBO);
      gl.deleteBuffer(floorVBO);
      gl.deleteBuffer(lineVBO);
      gl.deleteBuffer(sphereVBO);
      gl.deleteBuffer(sphereEBO);
      gl.deleteVertexArray(surfaceVAO);
      gl.deleteVertexArray(floorVAO);
      gl.deleteVertexArray(lineVAO);
      gl.deleteVertexArray(sphereVAO);
      gl.deleteProgram(surfaceProg);
      gl.deleteProgram(lineProg);
      gl.deleteProgram(sphereProg);
      if (loseContext) {
        try {
          gl.getExtension("WEBGL_lose_context")?.loseContext();
        } catch {
          // ignore if extension unavailable
        }
      }
    }
    canvas.width = 0;
    canvas.height = 0;
  }

  return {
    type: "webgl2",
    maxDim,
    isContextLost,
    uploadColormap,
    uploadScene,
    render,
    resetForPool,
    destroy,
  };
}

// ---------------------------------------------------------------------------
// Single-Slot Reusable WebGL2 Surface Pool
// ---------------------------------------------------------------------------

/** @type {{ canvas: HTMLCanvasElement, backend: ReturnType<typeof createWebGL2Backend>, inUse: boolean } | null} */
let webgl2Pool = null;
let pageHideHooked = false;

function disposeWebGL2Resources(canvas, backend) {
  if (backend && typeof backend.destroy === "function") {
    backend.destroy({ loseContext: true });
  }
  if (canvas) {
    canvas.width = 0;
    canvas.height = 0;
    if (canvas.parentNode) {
      canvas.remove();
    }
  }
}

/**
 * Cleanly destroy and release the module-level pooled WebGL2 context (if any).
 * Automatically invoked on page unload (`pagehide`) and exported for tests.
 */
export function releaseWebGL2Pool() {
  const entry = webgl2Pool;
  if (!entry) return;
  webgl2Pool = null;
  entry.inUse = false;
  disposeWebGL2Resources(entry.canvas, entry.backend);
}

function ensurePageHideHook() {
  if (pageHideHooked || typeof window === "undefined") return;
  pageHideHooked = true;
  window.addEventListener("pagehide", (event) => {
    if (event && event.persisted && webgl2Pool && webgl2Pool.inUse) return;
    releaseWebGL2Pool();
  });
}

function acquireWebGL2Surface() {
  ensurePageHideHook();

  if (webgl2Pool && !webgl2Pool.inUse) {
    if (webgl2Pool.backend && !webgl2Pool.backend.isContextLost()) {
      webgl2Pool.inUse = true;
      const canvas = webgl2Pool.canvas;
      canvas.className = "doe-s3d-canvas doe-s3d-surface";
      canvas.removeAttribute("style");
      return { canvas, backend: webgl2Pool.backend, poolEntry: webgl2Pool };
    }
    // Idle pooled context was lost — evict & dispose before creating a fresh slot
    releaseWebGL2Pool();
  }

  const canvas = document.createElement("canvas");
  canvas.className = "doe-s3d-canvas doe-s3d-surface";
  const backend = createWebGL2Backend(canvas);
  if (!backend) {
    canvas.width = 0;
    canvas.height = 0;
    return null;
  }

  if (!webgl2Pool) {
    webgl2Pool = { canvas, backend, inUse: true };
    return { canvas, backend, poolEntry: webgl2Pool };
  }

  // Pooled slot is currently occupied (e.g., two 3D surfaces mounted simultaneously)
  return { canvas, backend, poolEntry: null };
}

// ---------------------------------------------------------------------------
// High-DPI 2D Canvas Painter's-Algorithm Fallback Backend
// ---------------------------------------------------------------------------

function shadeSurfaceColor2D(rgb, normal, centerPos, cam) {
  let nx = normal[0], ny = normal[1], nz = normal[2];
  const vx = cam.eye[0] - centerPos[0];
  const vy = cam.eye[1] - centerPos[1];
  const vz = cam.eye[2] - centerPos[2];
  const vLen = Math.hypot(vx, vy, vz) || 1;
  const viewDir = [vx / vLen, vy / vLen, vz / vLen];

  let front = nx * viewDir[0] + ny * viewDir[1] + nz * viewDir[2] >= 0;
  if (!front) {
    nx = -nx;
    ny = -ny;
    nz = -nz;
  }

  const diff1 = Math.max(0, nx * cam.keyLightDir[0] + ny * cam.keyLightDir[1] + nz * cam.keyLightDir[2]);
  const diff2 = Math.max(0, nx * cam.fillLightDir[0] + ny * cam.fillLightDir[1] + nz * cam.fillLightDir[2]);
  const h = normalize3(
    cam.keyLightDir[0] + viewDir[0],
    cam.keyLightDir[1] + viewDir[1],
    cam.keyLightDir[2] + viewDir[2]
  );
  const spec = Math.pow(Math.max(0, nx * h[0] + ny * h[1] + nz * h[2]), 44);
  let shade = 0.56 + 0.38 * diff1 + 0.14 * diff2;
  if (!front) shade *= 0.84;

  const sp = spec * (front ? 48 : 18);
  const r = Math.min(255, Math.max(0, Math.round(rgb[0] * shade + sp)));
  const g = Math.min(255, Math.max(0, Math.round(rgb[1] * shade + sp)));
  const b = Math.min(255, Math.max(0, Math.round(rgb[2] * shade + sp)));
  return `rgb(${r},${g},${b})`;
}

function createCanvas2DBackend(canvas) {
  const ctx = canvas.getContext("2d");

  function drawLine3D(c, p0, p1, mvp, W, H) {
    const a = projectPoint(p0[0], p0[1], p0[2], mvp, W, H);
    const b = projectPoint(p1[0], p1[1], p1[2], mvp, W, H);
    if (!a.visible && !b.visible) return;
    c.beginPath();
    c.moveTo(a.x, a.y);
    c.lineTo(b.x, b.y);
    c.stroke();
  }

  function drawQuad3D(c, pts, mvp, W, H) {
    c.beginPath();
    for (let i = 0; i < pts.length; i++) {
      const sp = projectPoint(pts[i][0], pts[i][1], pts[i][2], mvp, W, H);
      if (i === 0) c.moveTo(sp.x, sp.y);
      else c.lineTo(sp.x, sp.y);
    }
    c.closePath();
  }

  function drawShadedSphere2D(c, sx, sy, radius, above) {
    const grad = c.createRadialGradient(
      sx - radius * 0.32,
      sy - radius * 0.32,
      radius * 0.1,
      sx,
      sy,
      radius
    );
    if (above) {
      grad.addColorStop(0, "#fca5a5");
      grad.addColorStop(0.35, "#dc2626");
      grad.addColorStop(1, "#7f1d1d");
    } else {
      grad.addColorStop(0, "#fce7f3");
      grad.addColorStop(0.42, "#f472b6");
      grad.addColorStop(1, "#9d174d");
    }
    c.beginPath();
    c.arc(sx, sy, radius, 0, Math.PI * 2);
    c.fillStyle = grad;
    c.fill();
    c.lineWidth = 0.8;
    c.strokeStyle = above ? "rgba(127, 29, 29, 0.75)" : "rgba(157, 23, 77, 0.65)";
    c.stroke();
  }

  function renderToContext(c, W, H, scale, scene, cam, opts, palette, exportSolidWhite = false) {
    c.save();
    c.setTransform(scale, 0, 0, scale, 0, 0);
    if (exportSolidWhite) {
      c.fillStyle = "#ffffff";
      c.fillRect(0, 0, W, H);
    } else {
      c.clearRect(0, 0, W, H);
    }

    if (!scene || !scene.valid) {
      c.restore();
      return true;
    }

    const { mvp, view, xBack, yBack, zBack } = cam;

    // 1. Back-wall translucent panels
    c.fillStyle = palette.wallFillCSS;
    drawQuad3D(c, [[xBack, -1, Z_MIN_W], [xBack, 1, Z_MIN_W], [xBack, 1, Z_MAX_W], [xBack, -1, Z_MAX_W]], mvp, W, H);
    c.fill();
    drawQuad3D(c, [[-1, yBack, Z_MIN_W], [1, yBack, Z_MIN_W], [1, yBack, Z_MAX_W], [-1, yBack, Z_MAX_W]], mvp, W, H);
    c.fill();
    if (!opts.showFloorContours || zBack !== Z_MIN_W) {
      drawQuad3D(c, [[-1, -1, zBack], [1, -1, zBack], [1, 1, zBack], [-1, 1, zBack]], mvp, W, H);
      c.fill();
    }

    // 2. Back-wall gridlines & box edges
    c.strokeStyle = palette.gridLineCSS;
    c.lineWidth = 1;
    for (let i = 0; i < scene.yTicks.length; i++) {
      const y = scene.yTicks[i].w;
      drawLine3D(c, [xBack, y, Z_MIN_W], [xBack, y, Z_MAX_W], mvp, W, H);
    }
    for (let i = 0; i < scene.zTicks.length; i++) {
      const z = scene.zTicks[i].w;
      drawLine3D(c, [xBack, -1, z], [xBack, 1, z], mvp, W, H);
      drawLine3D(c, [-1, yBack, z], [1, yBack, z], mvp, W, H);
    }
    for (let i = 0; i < scene.xTicks.length; i++) {
      const x = scene.xTicks[i].w;
      drawLine3D(c, [x, yBack, Z_MIN_W], [x, yBack, Z_MAX_W], mvp, W, H);
    }
    if (!opts.showFloorContours || zBack !== Z_MIN_W) {
      for (let i = 0; i < scene.xTicks.length; i++) {
        drawLine3D(c, [scene.xTicks[i].w, -1, zBack], [scene.xTicks[i].w, 1, zBack], mvp, W, H);
      }
      for (let i = 0; i < scene.yTicks.length; i++) {
        drawLine3D(c, [-1, scene.yTicks[i].w, zBack], [1, scene.yTicks[i].w, zBack], mvp, W, H);
      }
    }

    // Bounding box back & floor perimeter
    c.strokeStyle = palette.boxEdgeCSS;
    c.lineWidth = 1.1;
    drawLine3D(c, [-1, -1, Z_MIN_W], [1, -1, Z_MIN_W], mvp, W, H);
    drawLine3D(c, [1, -1, Z_MIN_W], [1, 1, Z_MIN_W], mvp, W, H);
    drawLine3D(c, [1, 1, Z_MIN_W], [-1, 1, Z_MIN_W], mvp, W, H);
    drawLine3D(c, [-1, 1, Z_MIN_W], [-1, -1, Z_MIN_W], mvp, W, H);
    drawLine3D(c, [xBack, yBack, Z_MIN_W], [xBack, yBack, Z_MAX_W], mvp, W, H);
    drawLine3D(c, [xBack, -yBack, Z_MIN_W], [xBack, -yBack, Z_MAX_W], mvp, W, H);
    drawLine3D(c, [-xBack, yBack, Z_MIN_W], [-xBack, yBack, Z_MAX_W], mvp, W, H);
    drawLine3D(c, [xBack, -1, Z_MAX_W], [xBack, 1, Z_MAX_W], mvp, W, H);
    drawLine3D(c, [-1, yBack, Z_MAX_W], [1, yBack, Z_MAX_W], mvp, W, H);

    // 3. Projected 2D Contour Floor
    const cmapName = opts.colormap;
    if (opts.showFloorContours) {
      c.save();
      c.globalAlpha = 0.88;
      for (let i = 0; i < scene.cells.length; i++) {
        const cell = scene.cells[i];
        const rgb = sampleColormap(cmapName, cell.zNormAvg);
        const r = Math.round(rgb[0] * 0.92 + 245 * 0.08);
        const g = Math.round(rgb[1] * 0.92 + 247 * 0.08);
        const b = Math.round(rgb[2] * 0.92 + 252 * 0.08);
        const col = `rgb(${r},${g},${b})`;
        c.beginPath();
        for (let k = 0; k < cell.verts.length; k++) {
          const sp = projectPoint(cell.verts[k][0], cell.verts[k][1], Z_MIN_W, mvp, W, H);
          if (k === 0) c.moveTo(sp.x, sp.y);
          else c.lineTo(sp.x, sp.y);
        }
        c.closePath();
        c.fillStyle = col;
        c.fill();
        c.strokeStyle = col;
        c.lineWidth = 0.6;
        c.stroke();
      }
      // Crisp floor contour isolines
      c.strokeStyle = "rgba(15, 23, 42, 0.45)";
      c.lineWidth = 0.9;
      c.beginPath();
      for (let i = 0; i < scene.cells.length; i++) {
        const segs = scene.cells[i].isoSegsFloor;
        if (!segs) continue;
        for (let s = 0; s < segs.length; s++) {
          const seg = segs[s];
          const a = projectPoint(seg[0], seg[1], seg[2], mvp, W, H);
          const b = projectPoint(seg[3], seg[4], seg[5], mvp, W, H);
          c.moveTo(a.x, a.y);
          c.lineTo(b.x, b.y);
        }
      }
      c.stroke();
      c.restore();
    }

    // 4. Painter's Algorithm Depth-Sorted List (3D Surface Cells + Design Points)
    const drawList = [];
    const wireStepX = scene.wireStep[0];
    const wireStepY = scene.wireStep[1];

    for (let i = 0; i < scene.cells.length; i++) {
      const cell = scene.cells[i];
      drawList.push({
        kind: 0,
        depth: viewDepth(cell.cx, cell.cy, cell.cz, view),
        cell,
      });
    }

    if (opts.showDesignPoints && scene.designPoints.length > 0) {
      for (let i = 0; i < scene.designPoints.length; i++) {
        const dp = scene.designPoints[i];
        const dPt = viewDepth(dp.xW, dp.yW, dp.zActualW, view);
        const dMid = viewDepth(dp.xW, dp.yW, 0.5 * (dp.zActualW + dp.zPredW), view);
        drawList.push({
          kind: 1,
          // Slight positive bias when above surface so spheres never sink into local quad
          depth: Math.max(dPt, dMid) + (dp.above ? 0.04 : -0.02),
          dp,
        });
      }
    }

    // Sort back-to-front (more negative viewZ first)
    drawList.sort((a, b) => a.depth - b.depth);

    const showIsolines = opts.showIsolines !== false;
    const sphereBaseR = Math.max(4.2, Math.min(8.5, Math.min(W, H) * 0.0115 * Math.sqrt(cam.zoom)));

    for (let i = 0; i < drawList.length; i++) {
      const item = drawList[i];
      if (item.kind === 0) {
        const cell = item.cell;
        const rgb = sampleColormap(cmapName, cell.zNormAvg);
        const fill = shadeSurfaceColor2D(rgb, cell.normal, [cell.cx, cell.cy, cell.cz], cam);

        c.beginPath();
        for (let k = 0; k < cell.verts.length; k++) {
          const sp = projectPoint(cell.verts[k][0], cell.verts[k][1], cell.verts[k][2], mvp, W, H);
          if (k === 0) c.moveTo(sp.x, sp.y);
          else c.lineTo(sp.x, sp.y);
        }
        c.closePath();
        c.fillStyle = fill;
        c.fill();

        if (opts.showWireframe && (cell.ix % wireStepX === 0 || cell.iy % wireStepY === 0)) {
          c.strokeStyle = "rgba(15, 23, 42, 0.16)";
          c.lineWidth = 0.65;
          c.stroke();
        } else {
          // Subtle same-color stroke eliminates subpixel hairline cracks
          c.strokeStyle = fill;
          c.lineWidth = 0.55;
          c.stroke();
        }

        if (showIsolines && cell.isoSegs3D) {
          c.strokeStyle = "rgba(15, 23, 42, 0.34)";
          c.lineWidth = 0.95;
          c.beginPath();
          for (let s = 0; s < cell.isoSegs3D.length; s++) {
            const seg = cell.isoSegs3D[s];
            const a = projectPoint(seg[0], seg[1], seg[2], mvp, W, H);
            const b = projectPoint(seg[3], seg[4], seg[5], mvp, W, H);
            c.moveTo(a.x, a.y);
            c.lineTo(b.x, b.y);
          }
          c.stroke();
        }
      } else {
        const dp = item.dp;
        const pAct = projectPoint(dp.xW, dp.yW, dp.zActualW, mvp, W, H);
        const pPred = projectPoint(dp.xW, dp.yW, dp.zPredW, mvp, W, H);
        if (!pAct.visible) continue;
        c.strokeStyle = dp.above ? palette.stemAboveCSS : palette.stemBelowCSS;
        c.lineWidth = 1.35;
        c.beginPath();
        c.moveTo(pAct.x, pAct.y);
        c.lineTo(pPred.x, pPred.y);
        c.stroke();
        drawShadedSphere2D(c, pAct.x, pAct.y, sphereBaseR, dp.above);
      }
    }

    // 5. Subtle translucent rose ring overlay for below-surface points (Design-Expert style)
    if (opts.showDesignPoints && scene.designPoints.length > 0) {
      for (let i = 0; i < scene.designPoints.length; i++) {
        const dp = scene.designPoints[i];
        if (dp.above) continue;
        const pAct = projectPoint(dp.xW, dp.yW, dp.zActualW, mvp, W, H);
        if (!pAct.visible) continue;
        c.save();
        c.beginPath();
        c.arc(pAct.x, pAct.y, sphereBaseR * 0.92, 0, Math.PI * 2);
        c.fillStyle = "rgba(249, 168, 212, 0.22)";
        c.fill();
        c.lineWidth = 1.3;
        c.strokeStyle = "rgba(236, 72, 153, 0.72)";
        c.stroke();
        c.restore();
      }
    }

    c.restore();
    return true;
  }

  return {
    type: "canvas2d",
    maxDim: 4096,
    uploadColormap() {},
    uploadScene() {},
    render(scene, cam, opts, palette, exportSolidWhite = false) {
      if (!ctx) return false;
      const scale = canvas.width / Math.max(1, cam.width);
      return renderToContext(ctx, cam.width, cam.height, scale, scene, cam, opts, palette, exportSolidWhite);
    },
    renderToContext,
    destroy() {},
  };
}

// ---------------------------------------------------------------------------
// Shared High-DPI 2D Overlay (Axes, Ticks, Titles, Colorbar & Hover Cue)
// ---------------------------------------------------------------------------

function drawTextWithHalo(ctx, text, x, y, fillStyle, haloStyle, haloWidth = 3) {
  ctx.save();
  ctx.lineJoin = "round";
  ctx.lineWidth = haloWidth;
  ctx.strokeStyle = haloStyle;
  ctx.strokeText(text, x, y);
  ctx.fillStyle = fillStyle;
  ctx.fillText(text, x, y);
  ctx.restore();
}

function renderOverlay2D(ctx, W, H, scale, scene, cam, opts, palette, hoverState = null) {
  ctx.save();
  ctx.setTransform(scale, 0, 0, scale, 0, 0);
  ctx.clearRect(0, 0, W, H);

  if (!scene || !scene.valid) {
    ctx.restore();
    return;
  }

  const { mvp, xFront, yFront, layout } = cam;
  const fontFamily = '-apple-system, BlinkMacSystemFont, "Segoe UI", Roboto, "Helvetica Neue", Arial, sans-serif';
  const tickFontSize = Math.max(10, Math.min(12, Math.round(W * 0.0155)));
  const titleFontSize = Math.max(11.5, Math.min(13.5, Math.round(W * 0.0175)));

  // Helper to render one horizontal floor axis (X or Y)
  const drawFloorAxis = (ticks, label, p0W, p1W, outNormalW, mapCoordToPt) => {
    const s0 = projectPoint(p0W[0], p0W[1], p0W[2], mvp, W, H);
    const s1 = projectPoint(p1W[0], p1W[1], p1W[2], mvp, W, H);
    const edgeLen = Math.hypot(s1.x - s0.x, s1.y - s0.y);
    if (edgeLen < 32) return;

    // Crisp axis spine
    ctx.strokeStyle = palette.axisSpineCSS;
    ctx.lineWidth = 1.35;
    ctx.beginPath();
    ctx.moveTo(s0.x, s0.y);
    ctx.lineTo(s1.x, s1.y);
    ctx.stroke();

    // Compute screen-space outward direction
    const midW = [0.5 * (p0W[0] + p1W[0]), 0.5 * (p0W[1] + p1W[1]), 0.5 * (p0W[2] + p1W[2])];
    const sMid = projectPoint(midW[0], midW[1], midW[2], mvp, W, H);
    const sMidOut = projectPoint(
      midW[0] + outNormalW[0] * 0.25,
      midW[1] + outNormalW[1] * 0.25,
      midW[2] + outNormalW[2] * 0.25,
      mvp,
      W,
      H
    );
    let ox = sMidOut.x - sMid.x;
    let oy = sMidOut.y - sMid.y;
    const oLen = Math.hypot(ox, oy);
    if (oLen < 1e-4) {
      ox = 0;
      oy = 1;
    } else {
      ox /= oLen;
      oy /= oLen;
    }

    // Thin ticks if crowded
    const minSpacing = 36;
    const stepSkip = ticks.length > 2 ? Math.max(1, Math.ceil((ticks.length * minSpacing) / Math.max(edgeLen, 1))) : 1;

    ctx.font = `500 ${tickFontSize}px ${fontFamily}`;
    ctx.textAlign = ox > 0.35 ? "left" : ox < -0.35 ? "right" : "center";
    ctx.textBaseline = oy > 0.35 ? "top" : oy < -0.35 ? "bottom" : "middle";

    for (let i = 0; i < ticks.length; i += stepSkip) {
      const tk = ticks[i];
      const ptW = mapCoordToPt(tk.w);
      const sp = projectPoint(ptW[0], ptW[1], ptW[2], mvp, W, H);

      ctx.strokeStyle = palette.axisSpineCSS;
      ctx.lineWidth = 1.2;
      ctx.beginPath();
      ctx.moveTo(sp.x, sp.y);
      ctx.lineTo(sp.x + ox * 5.5, sp.y + oy * 5.5);
      ctx.stroke();

      drawTextWithHalo(ctx, tk.text, sp.x + ox * 10, sp.y + oy * 10, palette.tickCSS, palette.haloCSS, 3);
    }

    // Axis title rotated smoothly parallel to the axis edge (always right-side-up)
    let angle = Math.atan2(s1.y - s0.y, s1.x - s0.x);
    if (angle > Math.PI / 2) angle -= Math.PI;
    if (angle < -Math.PI / 2) angle += Math.PI;

    const titleOffset = 48;
    const tx = Math.max(24, Math.min(W - layout.cbarW - 14, sMid.x + ox * titleOffset));
    const ty = Math.max(18, Math.min(H - 12, sMid.y + oy * titleOffset));

    ctx.save();
    ctx.translate(tx, ty);
    if (Math.abs(angle) < 1.15) ctx.rotate(angle);
    ctx.font = `600 ${titleFontSize}px ${fontFamily}`;
    ctx.textAlign = "center";
    ctx.textBaseline = "middle";
    drawTextWithHalo(ctx, label, 0, 0, palette.labelCSS, palette.haloCSS, 3.5);
    ctx.restore();
  };

  // X-axis along front Y edge (y = yFront, z = Z_MIN_W)
  drawFloorAxis(
    scene.xTicks,
    scene.xLabel,
    [-1, yFront, Z_MIN_W],
    [1, yFront, Z_MIN_W],
    [0, yFront, 0],
    (xw) => [xw, yFront, Z_MIN_W]
  );

  // Y-axis along front X edge (x = xFront, z = Z_MIN_W)
  drawFloorAxis(
    scene.yTicks,
    scene.yLabel,
    [xFront, -1, Z_MIN_W],
    [xFront, 1, Z_MIN_W],
    [xFront, 0, 0],
    (yw) => [xFront, yw, Z_MIN_W]
  );

  // Z-axis on leftmost silhouette vertical edge
  const zCorners = [
    [-1, -1],
    [1, -1],
    [-1, 1],
    [1, 1],
  ];
  let bestCorner = zCorners[0];
  let minScreenX = Infinity;
  for (let i = 0; i < zCorners.length; i++) {
    const sp = projectPoint(zCorners[i][0], zCorners[i][1], 0, mvp, W, H);
    if (sp.x < minScreenX) {
      minScreenX = sp.x;
      bestCorner = zCorners[i];
    }
  }
  const zBot = projectPoint(bestCorner[0], bestCorner[1], Z_MIN_W, mvp, W, H);
  const zTop = projectPoint(bestCorner[0], bestCorner[1], Z_MAX_W, mvp, W, H);
  const zEdgeLen = Math.hypot(zTop.x - zBot.x, zTop.y - zBot.y);

  if (zEdgeLen >= 34) {
    ctx.strokeStyle = palette.axisSpineCSS;
    ctx.lineWidth = 1.35;
    ctx.beginPath();
    ctx.moveTo(zBot.x, zBot.y);
    ctx.lineTo(zTop.x, zTop.y);
    ctx.stroke();

    ctx.font = `500 ${tickFontSize}px ${fontFamily}`;
    ctx.textAlign = "right";
    ctx.textBaseline = "middle";

    const stepSkipZ = scene.zTicks.length > 2
      ? Math.max(1, Math.ceil((scene.zTicks.length * 24) / Math.max(zEdgeLen, 1)))
      : 1;
    let maxZTickW = 24;
    let sumX = 0, sumY = 0, cnt = 0;

    for (let i = 0; i < scene.zTicks.length; i += stepSkipZ) {
      const tk = scene.zTicks[i];
      const sp = projectPoint(bestCorner[0], bestCorner[1], tk.w, mvp, W, H);
      ctx.strokeStyle = palette.axisSpineCSS;
      ctx.lineWidth = 1.2;
      ctx.beginPath();
      ctx.moveTo(sp.x, sp.y);
      ctx.lineTo(sp.x - 5.5, sp.y);
      ctx.stroke();

      const tw = ctx.measureText(tk.text).width;
      if (tw > maxZTickW) maxZTickW = tw;
      drawTextWithHalo(ctx, tk.text, sp.x - 9, sp.y, palette.tickCSS, palette.haloCSS, 3);
      sumX += sp.x;
      sumY += sp.y;
      cnt++;
    }

    const zMidX = cnt > 0 ? sumX / cnt : 0.5 * (zBot.x + zTop.x);
    const zMidY = cnt > 0 ? sumY / cnt : 0.5 * (zBot.y + zTop.y);
    const titleX = Math.max(15, zMidX - maxZTickW - 22);

    ctx.save();
    ctx.translate(titleX, zMidY);
    ctx.rotate(-Math.PI / 2);
    ctx.font = `600 ${titleFontSize}px ${fontFamily}`;
    ctx.textAlign = "center";
    ctx.textBaseline = "middle";
    drawTextWithHalo(ctx, scene.zLabel, 0, 0, palette.labelCSS, palette.haloCSS, 3.5);
    ctx.restore();
  }

  // Right-side Publication Colorbar Legend
  const barW = 14;
  const barTop = Math.max(52, layout.padTop + 18);
  const barBottom = Math.min(H - 36, H - layout.padBottom + 6);
  const barH = Math.max(90, barBottom - barTop);
  const barX = W - layout.cbarW + 4;

  // Colorbar title above gradient
  ctx.save();
  ctx.font = `600 ${Math.max(10.5, tickFontSize)}px ${fontFamily}`;
  ctx.textAlign = "center";
  ctx.textBaseline = "bottom";
  const maxCbarTitleW = layout.cbarW + 4;
  let cbarTitle = scene.zLabel;
  if (ctx.measureText(cbarTitle).width > maxCbarTitleW && cbarTitle.length > 12) {
    while (cbarTitle.length > 4 && ctx.measureText(`${cbarTitle}…`).width > maxCbarTitleW) {
      cbarTitle = cbarTitle.slice(0, -1);
    }
    cbarTitle = `${cbarTitle}…`;
  }
  drawTextWithHalo(ctx, cbarTitle, barX + layout.cbarW * 0.42, barTop - 10, palette.labelCSS, palette.haloCSS, 3);
  ctx.restore();

  // Gradient fill using exact colormap LUT
  const grad = ctx.createLinearGradient(0, barTop + barH, 0, barTop);
  const stopsCount = 16;
  for (let i = 0; i <= stopsCount; i++) {
    const t = i / stopsCount;
    const rgb = sampleColormap(opts.colormap, t);
    grad.addColorStop(t, `rgb(${rgb[0]},${rgb[1]},${rgb[2]})`);
  }
  ctx.fillStyle = grad;
  ctx.fillRect(barX, barTop, barW, barH);
  ctx.strokeStyle = palette.cbarBorderCSS;
  ctx.lineWidth = 1;
  ctx.strokeRect(barX + 0.5, barTop + 0.5, barW - 1, barH - 1);

  // Colorbar ticks
  ctx.font = `500 ${Math.max(10, tickFontSize - 0.5)}px ${fontFamily}`;
  ctx.textAlign = "left";
  ctx.textBaseline = "middle";
  let lastTickY = Infinity;
  for (let i = 0; i < scene.cbarTicks.length; i++) {
    const tk = scene.cbarTicks[i];
    const ty = barTop + (1 - tk.t) * barH;
    if (Math.abs(ty - lastTickY) < 16) continue;
    lastTickY = ty;
    ctx.strokeStyle = palette.cbarBorderCSS;
    ctx.lineWidth = 1;
    ctx.beginPath();
    ctx.moveTo(barX + barW, ty);
    ctx.lineTo(barX + barW + 4.5, ty);
    ctx.stroke();
    drawTextWithHalo(ctx, tk.text, barX + barW + 7, ty, palette.tickCSS, palette.haloCSS, 2.5);
  }

  // Hover indicator (only on live interactive screen, never in exported PNG)
  if (hoverState && !palette.isExport) {
    if (hoverState.kind === "surface") {
      const sp = projectPoint(hoverState.wx, hoverState.wy, hoverState.wz, mvp, W, H);
      const spFloor = projectPoint(hoverState.wx, hoverState.wy, Z_MIN_W, mvp, W, H);
      if (sp.visible) {
        if (opts.showFloorContours && spFloor.visible) {
          ctx.save();
          ctx.setLineDash([3, 3]);
          ctx.strokeStyle = palette.hoverDropCSS;
          ctx.lineWidth = 1.15;
          ctx.beginPath();
          ctx.moveTo(sp.x, sp.y);
          ctx.lineTo(spFloor.x, spFloor.y);
          ctx.stroke();
          ctx.setLineDash([]);
          ctx.beginPath();
          ctx.arc(spFloor.x, spFloor.y, 2.8, 0, Math.PI * 2);
          ctx.fillStyle = palette.hoverMarkerStroke;
          ctx.fill();
          ctx.restore();
        }
        ctx.save();
        ctx.beginPath();
        ctx.arc(sp.x, sp.y, 5, 0, Math.PI * 2);
        ctx.fillStyle = palette.hoverMarkerFill;
        ctx.fill();
        ctx.lineWidth = 2;
        ctx.strokeStyle = palette.hoverMarkerStroke;
        ctx.stroke();
        ctx.restore();

        // Matching pointer triangle on colorbar
        const hy = barTop + (1 - hoverState.zNorm) * barH;
        ctx.save();
        ctx.fillStyle = palette.labelCSS;
        ctx.beginPath();
        ctx.moveTo(barX - 1, hy);
        ctx.lineTo(barX - 6, hy - 3.5);
        ctx.lineTo(barX - 6, hy + 3.5);
        ctx.closePath();
        ctx.fill();
        ctx.restore();
      }
    } else if (hoverState.kind === "point") {
      const dp = hoverState.point;
      const sp = projectPoint(dp.xW, dp.yW, dp.zActualW, mvp, W, H);
      if (sp.visible) {
        ctx.save();
        ctx.beginPath();
        ctx.arc(sp.x, sp.y, 9.5, 0, Math.PI * 2);
        ctx.strokeStyle = dp.above ? "#ef4444" : "#ec4899";
        ctx.lineWidth = 2;
        ctx.stroke();
        ctx.restore();
      }
    }
  }

  ctx.restore();
}

// ---------------------------------------------------------------------------
// Public API: createSurface3D(container, data, options = {})
// ---------------------------------------------------------------------------

function shortestAngleDelta(from, to) {
  let diff = ((to - from + Math.PI) % (2 * Math.PI)) - Math.PI;
  if (diff < -Math.PI) diff += 2 * Math.PI;
  return diff;
}

function resolveInitialOptions(data, options) {
  const d = data && typeof data === "object" ? data : {};
  const o = options && typeof options === "object" ? options : {};
  return {
    colormap: resolveColormapName(o.colormap ?? d.colormap ?? "design-expert"),
    showFloorContours: (o.showFloorContours ?? d.showFloorContours ?? true) !== false,
    showWireframe: (o.showWireframe ?? d.showWireframe ?? true) !== false,
    showDesignPoints: (o.showDesignPoints ?? d.showDesignPoints ?? true) !== false,
    showIsolines: (o.showIsolines ?? d.showIsolines ?? true) !== false,
    nContourLevels: Number(o.nContourLevels ?? d.nContourLevels ?? 10) || 10,
    theme: (o.theme ?? d.theme ?? "light") === "dark" ? "dark" : "light",
    showToolbar: o.showToolbar !== false,
    showStatusChip: o.showStatusChip !== false,
    forceFallback2D: Boolean(o.forceFallback2D),
    onHover: typeof o.onHover === "function" ? o.onHover : null,
    onCameraChange: typeof o.onCameraChange === "function" ? o.onCameraChange : null,
  };
}

/**
 * Create an interactive WebGL2 (with 2D Canvas painter's-algorithm fallback)
 * 3D Response Surface renderer inside `container`.
 */
export function createSurface3D(container, data, options = {}) {
  if (!container) {
    throw new Error("createSurface3D requires a valid DOM container element.");
  }

  ensureStylesInjected();

  const opts = resolveInitialOptions(data, options);

  // Camera state (preserved across update() calls!)
  const initPreset = VIEW_PRESETS.isometric;
  const camera = {
    azimuth: Number.isFinite(options?.camera?.azimuth) ? options.camera.azimuth : initPreset.azimuth,
    elevation: Number.isFinite(options?.camera?.elevation) ? options.camera.elevation : initPreset.elevation,
    zoom: Number.isFinite(options?.camera?.zoom) ? options.camera.zoom : initPreset.zoom,
  };
  let activePreset = "isometric";

  // Build DOM structure inside container
  container.innerHTML = "";
  const root = document.createElement("div");
  root.className = "doe-s3d-root";
  root.dataset.theme = opts.theme;
  root.tabIndex = 0;
  root.setAttribute("role", "img");
  root.setAttribute("aria-label", "Interactive 3D Response Surface Plot");

  let poolEntry = null;
  let webglBackend = null;
  let surfaceCanvas = null;
  let fallbackCanvas = null;
  let backend = null;

  if (!opts.forceFallback2D) {
    const acquired = acquireWebGL2Surface();
    if (acquired) {
      surfaceCanvas = acquired.canvas;
      backend = acquired.backend;
      webglBackend = acquired.backend;
      poolEntry = acquired.poolEntry;
    }
  }

  if (!backend) {
    surfaceCanvas = document.createElement("canvas");
    surfaceCanvas.className = "doe-s3d-canvas doe-s3d-surface";
    backend = createCanvas2DBackend(surfaceCanvas);
  }

  const overlayCanvas = document.createElement("canvas");
  overlayCanvas.className = "doe-s3d-canvas doe-s3d-overlay";
  const overlayCtx = overlayCanvas.getContext("2d");

  root.appendChild(surfaceCanvas);
  root.appendChild(overlayCanvas);

  // Preset view buttons (Isometric, Top, Front, Side)
  const toolbar = document.createElement("div");
  toolbar.className = "doe-s3d-toolbar";
  const presetButtons = new Map();
  const presetList = [
    ["isometric", "Isometric"],
    ["top", "Top"],
    ["front", "Front"],
    ["side", "Side"],
  ];
  for (const [key, label] of presetList) {
    const btn = document.createElement("button");
    btn.type = "button";
    btn.className = `doe-s3d-btn${key === activePreset ? " is-active" : ""}`;
    btn.textContent = label;
    btn.dataset.view = key;
    btn.addEventListener("click", (e) => {
      e.stopPropagation();
      setView(key, true);
    });
    toolbar.appendChild(btn);
    presetButtons.set(key, btn);
  }
  if (!opts.showToolbar) toolbar.style.display = "none";
  root.appendChild(toolbar);

  // Hover & Z-range glass readout chip
  const statusChip = document.createElement("div");
  statusChip.className = "doe-s3d-chip";
  if (!opts.showStatusChip) statusChip.style.display = "none";
  root.appendChild(statusChip);

  // Empty/invalid state overlay
  const emptyEl = document.createElement("div");
  emptyEl.className = "doe-s3d-empty";
  emptyEl.style.display = "none";
  root.appendChild(emptyEl);

  container.appendChild(root);

  root.dataset.backend = backend.type;

  let currentRawData = data;
  let scene = buildScene(currentRawData, opts);
  backend.uploadColormap(opts.colormap);
  backend.uploadScene(scene);

  let cssW = 0;
  let cssH = 0;
  let dpr = 1;
  let lastCamState = null;
  let hoverState = null;
  let destroyed = false;
  let rafId = 0;
  let animRafId = 0;
  let hoverRafId = 0;
  let pendingHoverCoords = null;

  function syncPresetButtons() {
    for (const [key, btn] of presetButtons.entries()) {
      btn.classList.toggle("is-active", key === activePreset);
    }
  }

  function updateStatusChip() {
    if (!opts.showStatusChip) return;
    if (!scene || !scene.valid) {
      statusChip.textContent = scene?.message || "No surface data";
      return;
    }
    if (hoverState && hoverState.kind === "point") {
      const dp = hoverState.point;
      const dotColor = dp.above ? "#dc2626" : "#ec4899";
      const resSign = dp.residual >= 0 ? "+" : "";
      statusChip.innerHTML =
        `<span class="doe-s3d-dot" style="background:${dotColor}"></span>` +
        `<strong>Std #${dp.stdOrder}</strong> · ` +
        `${escapeHtml(scene.xLabel)}: ${formatNumber(dp.x, scene.xStep)} · ` +
        `${escapeHtml(scene.yLabel)}: ${formatNumber(dp.y, scene.yStep)} · ` +
        `<strong>Actual: ${formatNumber(dp.zActual, scene.zStep)}</strong> ` +
        `(Pred: ${formatNumber(dp.zPredicted, scene.zStep)}, Δ ${resSign}${formatNumber(dp.residual, scene.zStep)})`;
      return;
    }
    if (hoverState && hoverState.kind === "surface") {
      const rgb = sampleColormap(opts.colormap, hoverState.zNorm);
      statusChip.innerHTML =
        `<span class="doe-s3d-dot" style="background:rgb(${rgb[0]},${rgb[1]},${rgb[2]})"></span>` +
        `${escapeHtml(scene.xLabel)}: <strong>${formatNumber(hoverState.x, scene.xStep)}</strong> · ` +
        `${escapeHtml(scene.yLabel)}: <strong>${formatNumber(hoverState.y, scene.yStep)}</strong> · ` +
        `${escapeHtml(scene.zLabel)}: <strong>${formatNumber(hoverState.z, scene.zStep)}</strong>`;
      return;
    }
    const zMinTxt = formatNumber(scene.zSurfMin, scene.zStep);
    const zMaxTxt = formatNumber(scene.zSurfMax, scene.zStep);
    const ptsTag = opts.showDesignPoints && scene.designPoints.length > 0
      ? ` · ${scene.designPoints.length} design pts`
      : "";
    statusChip.innerHTML =
      `<strong>${escapeHtml(scene.zLabel)}</strong>: ${zMinTxt} – ${zMaxTxt}${ptsTag} · ` +
      `Drag to orbit · Scroll to zoom`;
  }

  function escapeHtml(str) {
    return String(str ?? "")
      .replace(/&/g, "&amp;")
      .replace(/</g, "&lt;")
      .replace(/>/g, "&gt;")
      .replace(/"/g, "&quot;");
  }

  function syncCanvasSize(pxW, pxH) {
    if (surfaceCanvas.width !== pxW) surfaceCanvas.width = pxW;
    if (surfaceCanvas.height !== pxH) surfaceCanvas.height = pxH;
    if (fallbackCanvas) {
      if (fallbackCanvas.width !== pxW) fallbackCanvas.width = pxW;
      if (fallbackCanvas.height !== pxH) fallbackCanvas.height = pxH;
    }
    if (overlayCanvas.width !== pxW) overlayCanvas.width = pxW;
    if (overlayCanvas.height !== pxH) overlayCanvas.height = pxH;
  }

  function switchToFallback2D() {
    if (backend.type !== "webgl2") return;
    if (!fallbackCanvas) {
      fallbackCanvas = document.createElement("canvas");
      fallbackCanvas.className = "doe-s3d-canvas doe-s3d-surface-fallback";
      root.insertBefore(fallbackCanvas, overlayCanvas);
    }
    const pxW = Math.max(1, surfaceCanvas.width || Math.round((cssW || 640) * dpr));
    const pxH = Math.max(1, surfaceCanvas.height || Math.round((cssH || 440) * dpr));
    fallbackCanvas.width = pxW;
    fallbackCanvas.height = pxH;
    surfaceCanvas.style.visibility = "hidden";
    backend = createCanvas2DBackend(fallbackCanvas);
    root.dataset.backend = backend.type;
  }

  function resize() {
    if (destroyed) return false;
    const rect = root.getBoundingClientRect();
    const w = Math.floor(rect.width || container.clientWidth || 640);
    const h = Math.floor(rect.height || container.clientHeight || 440);
    if (w <= 0 || h <= 0) return false;
    const nextDpr = Math.min(window.devicePixelRatio || 1, 2.5);
    if (w === cssW && h === cssH && nextDpr === dpr) return false;

    cssW = w;
    cssH = h;
    dpr = nextDpr;

    const pxW = Math.max(1, Math.round(cssW * dpr));
    const pxH = Math.max(1, Math.round(cssH * dpr));
    syncCanvasSize(pxW, pxH);
    renderNow();
    return true;
  }

  function renderNow() {
    if (destroyed) return;
    if (cssW <= 0 || cssH <= 0) {
      const rect = root.getBoundingClientRect();
      cssW = Math.floor(rect.width || container.clientWidth || 640);
      cssH = Math.floor(rect.height || container.clientHeight || 440);
      if (cssW <= 0 || cssH <= 0) return;
      dpr = Math.min(window.devicePixelRatio || 1, 2.5);
      syncCanvasSize(Math.max(1, Math.round(cssW * dpr)), Math.max(1, Math.round(cssH * dpr)));
    }

    if (!scene || !scene.valid) {
      emptyEl.style.display = "flex";
      emptyEl.textContent = scene?.message || "No valid surface data.";
    } else {
      emptyEl.style.display = "none";
    }

    const palette = getPalette(opts.theme, false);
    lastCamState = computeCameraState(camera, cssW, cssH, false);
    const ok = backend.render(scene, lastCamState, opts, palette, false);
    if (!ok && backend.type === "webgl2") {
      // Seamless runtime fallback if GPU context fails
      switchToFallback2D();
      backend.render(scene, lastCamState, opts, palette, false);
    }
    if (overlayCtx) {
      renderOverlay2D(overlayCtx, cssW, cssH, dpr, scene, lastCamState, opts, palette, hoverState);
    }
    updateStatusChip();
  }

  function scheduleRender() {
    if (destroyed || rafId) return;
    rafId = requestAnimationFrame(() => {
      rafId = 0;
      renderNow();
    });
  }

  function cancelCameraAnim() {
    if (animRafId) {
      cancelAnimationFrame(animRafId);
      animRafId = 0;
    }
  }

  function animateCameraTo(target, durationMs = 240) {
    cancelCameraAnim();
    const startAz = camera.azimuth;
    const startEl = camera.elevation;
    const startZoom = camera.zoom;
    const dAz = shortestAngleDelta(startAz, target.azimuth);
    const dEl = target.elevation - startEl;
    const dZoom = target.zoom - startZoom;
    const t0 = performance.now();

    const step = (now) => {
      if (destroyed) return;
      const u = Math.min(1, (now - t0) / durationMs);
      const ease = 1 - Math.pow(1 - u, 3);
      camera.azimuth = startAz + dAz * ease;
      camera.elevation = startEl + dEl * ease;
      camera.zoom = startZoom + dZoom * ease;
      renderNow();
      if (opts.onCameraChange) opts.onCameraChange(getCamera());
      if (u < 1) {
        animRafId = requestAnimationFrame(step);
      } else {
        animRafId = 0;
      }
    };
    animRafId = requestAnimationFrame(step);
  }

  function setView(presetName, animate = false) {
    const key = VIEW_PRESETS[presetName] ? presetName : "isometric";
    const target = VIEW_PRESETS[key];
    activePreset = key;
    syncPresetButtons();
    if (animate) {
      animateCameraTo(target, 260);
    } else {
      cancelCameraAnim();
      camera.azimuth = target.azimuth;
      camera.elevation = target.elevation;
      camera.zoom = target.zoom;
      renderNow();
      if (opts.onCameraChange) opts.onCameraChange(getCamera());
    }
  }

  function resetCamera(animate = false) {
    setView("isometric", animate);
  }

  function setCamera(nextCam) {
    if (!nextCam || typeof nextCam !== "object") return;
    cancelCameraAnim();
    if (Number.isFinite(nextCam.azimuth)) camera.azimuth = nextCam.azimuth;
    if (Number.isFinite(nextCam.elevation)) {
      camera.elevation = Math.max(MIN_ELEV, Math.min(MAX_ELEV, nextCam.elevation));
    }
    if (Number.isFinite(nextCam.zoom)) {
      camera.zoom = Math.max(MIN_ZOOM, Math.min(MAX_ZOOM, nextCam.zoom));
    }
    activePreset = null;
    syncPresetButtons();
    renderNow();
    if (opts.onCameraChange) opts.onCameraChange(getCamera());
  }

  function getCamera() {
    return { azimuth: camera.azimuth, elevation: camera.elevation, zoom: camera.zoom };
  }

  // -------------------------------------------------------------------------
  // Interactive Pointer, Wheel, Touch Pinch & Keyboard Handlers
  // -------------------------------------------------------------------------

  const activePointers = new Map();
  let isDragging = false;
  let lastDragX = 0;
  let lastDragY = 0;
  let lastPinchDist = 0;

  function onPointerDown(e) {
    if (e.button !== 0 && e.pointerType === "mouse") return;
    cancelCameraAnim();
    activePointers.set(e.pointerId, { x: e.clientX, y: e.clientY });
    try {
      overlayCanvas.setPointerCapture(e.pointerId);
    } catch {
      // ignore if capture unavailable
    }

    if (activePointers.size === 1) {
      isDragging = true;
      lastDragX = e.clientX;
      lastDragY = e.clientY;
      hoverState = null;
      root.classList.add("is-dragging");
    } else if (activePointers.size === 2) {
      isDragging = false;
      const pts = [...activePointers.values()];
      lastPinchDist = Math.hypot(pts[1].x - pts[0].x, pts[1].y - pts[0].y);
    }
  }

  function onPointerMove(e) {
    if (activePointers.has(e.pointerId)) {
      activePointers.set(e.pointerId, { x: e.clientX, y: e.clientY });
    }

    if (activePointers.size === 2) {
      const pts = [...activePointers.values()];
      const dist = Math.hypot(pts[1].x - pts[0].x, pts[1].y - pts[0].y);
      if (lastPinchDist > 4 && dist > 4) {
        camera.zoom = Math.max(MIN_ZOOM, Math.min(MAX_ZOOM, camera.zoom * (dist / lastPinchDist)));
        activePreset = null;
        syncPresetButtons();
        scheduleRender();
        if (opts.onCameraChange) opts.onCameraChange(getCamera());
      }
      lastPinchDist = dist;
      return;
    }

    if (isDragging) {
      const dx = e.clientX - lastDragX;
      const dy = e.clientY - lastDragY;
      lastDragX = e.clientX;
      lastDragY = e.clientY;
      if (dx !== 0 || dy !== 0) {
        camera.azimuth -= dx * 0.0075;
        camera.elevation = Math.max(MIN_ELEV, Math.min(MAX_ELEV, camera.elevation + dy * 0.0075));
        activePreset = null;
        syncPresetButtons();
        scheduleRender();
        if (opts.onCameraChange) opts.onCameraChange(getCamera());
      }
      return;
    }

    // Hover picking (rAF-throttled)
    const rect = overlayCanvas.getBoundingClientRect();
    pendingHoverCoords = { x: e.clientX - rect.left, y: e.clientY - rect.top };
    if (!hoverRafId) {
      hoverRafId = requestAnimationFrame(() => {
        hoverRafId = 0;
        if (destroyed || isDragging || !pendingHoverCoords || !lastCamState) return;
        const nextHover = pickHoverTarget(pendingHoverCoords.x, pendingHoverCoords.y, scene, lastCamState, opts);
        hoverState = nextHover;
        if (opts.onHover) opts.onHover(nextHover);
        if (overlayCtx) {
          const palette = getPalette(opts.theme, false);
          renderOverlay2D(overlayCtx, cssW, cssH, dpr, scene, lastCamState, opts, palette, hoverState);
        }
        updateStatusChip();
      });
    }
  }

  function onPointerUp(e) {
    activePointers.delete(e.pointerId);
    try {
      if (overlayCanvas.hasPointerCapture(e.pointerId)) {
        overlayCanvas.releasePointerCapture(e.pointerId);
      }
    } catch {
      // ignore
    }
    if (activePointers.size === 0) {
      isDragging = false;
      root.classList.remove("is-dragging");
    } else if (activePointers.size === 1) {
      const remaining = [...activePointers.values()][0];
      isDragging = true;
      lastDragX = remaining.x;
      lastDragY = remaining.y;
    }
  }

  function onPointerLeave() {
    if (isDragging) return;
    if (hoverState !== null) {
      hoverState = null;
      if (opts.onHover) opts.onHover(null);
      if (overlayCtx && lastCamState) {
        const palette = getPalette(opts.theme, false);
        renderOverlay2D(overlayCtx, cssW, cssH, dpr, scene, lastCamState, opts, palette, null);
      }
      updateStatusChip();
    }
  }

  function onWheel(e) {
    e.preventDefault();
    cancelCameraAnim();
    const factor = Math.exp(-e.deltaY * 0.0012);
    camera.zoom = Math.max(MIN_ZOOM, Math.min(MAX_ZOOM, camera.zoom * factor));
    activePreset = null;
    syncPresetButtons();
    scheduleRender();
    if (opts.onCameraChange) opts.onCameraChange(getCamera());
  }

  function onDblClick(e) {
    e.preventDefault();
    resetCamera(true);
  }

  function onKeyDown(e) {
    let handled = true;
    switch (e.key) {
      case "ArrowLeft": camera.azimuth += 0.09; break;
      case "ArrowRight": camera.azimuth -= 0.09; break;
      case "ArrowUp": camera.elevation = Math.min(MAX_ELEV, camera.elevation + 0.07); break;
      case "ArrowDown": camera.elevation = Math.max(MIN_ELEV, camera.elevation - 0.07); break;
      case "+": case "=": camera.zoom = Math.min(MAX_ZOOM, camera.zoom * 1.1); break;
      case "-": case "_": camera.zoom = Math.max(MIN_ZOOM, camera.zoom / 1.1); break;
      case "r": case "R": resetCamera(true); return;
      default: handled = false;
    }
    if (handled) {
      e.preventDefault();
      activePreset = null;
      syncPresetButtons();
      scheduleRender();
      if (opts.onCameraChange) opts.onCameraChange(getCamera());
    }
  }

  function onContextLost(e) {
    e.preventDefault();
    if (destroyed) return;
    if (backend.type === "webgl2") {
      // Keep rendering via a dedicated Canvas2D fallback while context is lost
      switchToFallback2D();
      scheduleRender();
    }
  }

  function onContextRestored() {
    if (destroyed || opts.forceFallback2D) return;
    const restored = createWebGL2Backend(surfaceCanvas);
    if (restored) {
      backend = restored;
      webglBackend = restored;
      if (poolEntry && webgl2Pool === poolEntry) {
        poolEntry.backend = restored;
      }
      if (fallbackCanvas) {
        fallbackCanvas.width = 0;
        fallbackCanvas.height = 0;
        fallbackCanvas.remove();
        fallbackCanvas = null;
      }
      surfaceCanvas.style.visibility = "";
      root.dataset.backend = backend.type;
      backend.uploadColormap(opts.colormap);
      backend.uploadScene(scene);
      if (cssW > 0 && cssH > 0) {
        syncCanvasSize(Math.max(1, Math.round(cssW * dpr)), Math.max(1, Math.round(cssH * dpr)));
      }
      scheduleRender();
    }
  }

  overlayCanvas.addEventListener("pointerdown", onPointerDown);
  overlayCanvas.addEventListener("pointermove", onPointerMove);
  overlayCanvas.addEventListener("pointerup", onPointerUp);
  overlayCanvas.addEventListener("pointercancel", onPointerUp);
  overlayCanvas.addEventListener("pointerleave", onPointerLeave);
  overlayCanvas.addEventListener("wheel", onWheel, { passive: false });
  overlayCanvas.addEventListener("dblclick", onDblClick);
  root.addEventListener("keydown", onKeyDown);
  surfaceCanvas.addEventListener("webglcontextlost", onContextLost);
  surfaceCanvas.addEventListener("webglcontextrestored", onContextRestored);

  // Responsive ResizeObserver
  let resizeObserver = null;
  const onWindowResize = () => resize();
  if (typeof ResizeObserver !== "undefined") {
    resizeObserver = new ResizeObserver(() => resize());
    resizeObserver.observe(root);
  } else {
    window.addEventListener("resize", onWindowResize);
  }

  // Initial synchronous size & render (single pass; avoid duplicate render when resize already rendered)
  const didInitialRender = resize();
  if (!didInitialRender && cssW > 0 && cssH > 0) renderNow();

  // -------------------------------------------------------------------------
  // Public Surface3DHandle Methods
  // -------------------------------------------------------------------------

  /**
   * Smoothly update surface data & labels in-place WITHOUT resetting camera angle.
   */
  function update(newData, newOptions) {
    if (destroyed) return;
    currentRawData = newData;
    let cmapChanged = false;

    const mergedSrc = [newData, newOptions];
    for (const src of mergedSrc) {
      if (!src || typeof src !== "object") continue;
      if (src.colormap !== undefined) {
        const nextCmap = resolveColormapName(src.colormap);
        if (nextCmap !== opts.colormap) {
          opts.colormap = nextCmap;
          cmapChanged = true;
        }
      }
      if (src.theme !== undefined) {
        opts.theme = src.theme === "dark" ? "dark" : "light";
        root.dataset.theme = opts.theme;
      }
      if (src.showFloorContours !== undefined) opts.showFloorContours = Boolean(src.showFloorContours);
      if (src.showWireframe !== undefined) opts.showWireframe = Boolean(src.showWireframe);
      if (src.showDesignPoints !== undefined) opts.showDesignPoints = Boolean(src.showDesignPoints);
      if (src.showIsolines !== undefined) opts.showIsolines = Boolean(src.showIsolines);
      if (src.nContourLevels !== undefined) opts.nContourLevels = Number(src.nContourLevels) || 10;
      if (src.showToolbar !== undefined) {
        opts.showToolbar = Boolean(src.showToolbar);
        toolbar.style.display = opts.showToolbar ? "" : "none";
      }
      if (src.showStatusChip !== undefined) {
        opts.showStatusChip = Boolean(src.showStatusChip);
        statusChip.style.display = opts.showStatusChip ? "" : "none";
      }
    }

    scene = buildScene(currentRawData, opts);
    if (cmapChanged) backend.uploadColormap(opts.colormap);
    backend.uploadScene(scene);
    hoverState = null;
    renderNow();
  }

  function setColormap(name) {
    if (destroyed) return;
    opts.colormap = resolveColormapName(name);
    backend.uploadColormap(opts.colormap);
    renderNow();
  }

  function setTheme(theme) {
    if (destroyed) return;
    opts.theme = theme === "dark" ? "dark" : "light";
    root.dataset.theme = opts.theme;
    renderNow();
  }

  function setOptions(nextOpts = {}) {
    if (destroyed || !nextOpts || typeof nextOpts !== "object") return;
    let needsSceneRebuild = false;
    let cmapChanged = false;

    if (nextOpts.colormap !== undefined) {
      opts.colormap = resolveColormapName(nextOpts.colormap);
      cmapChanged = true;
    }
    if (nextOpts.theme !== undefined) {
      opts.theme = nextOpts.theme === "dark" ? "dark" : "light";
      root.dataset.theme = opts.theme;
    }
    if (nextOpts.showFloorContours !== undefined) opts.showFloorContours = Boolean(nextOpts.showFloorContours);
    if (nextOpts.showWireframe !== undefined) opts.showWireframe = Boolean(nextOpts.showWireframe);
    if (nextOpts.showIsolines !== undefined) opts.showIsolines = Boolean(nextOpts.showIsolines);
    if (nextOpts.showDesignPoints !== undefined) {
      const next = Boolean(nextOpts.showDesignPoints);
      if (next !== opts.showDesignPoints) {
        opts.showDesignPoints = next;
        needsSceneRebuild = true;
      }
    }
    if (nextOpts.nContourLevels !== undefined) {
      const nextLvls = Math.max(4, Math.min(24, Number(nextOpts.nContourLevels) || 10));
      if (nextLvls !== opts.nContourLevels) {
        opts.nContourLevels = nextLvls;
        needsSceneRebuild = true;
      }
    }
    if (nextOpts.showToolbar !== undefined) {
      opts.showToolbar = Boolean(nextOpts.showToolbar);
      toolbar.style.display = opts.showToolbar ? "" : "none";
    }
    if (nextOpts.showStatusChip !== undefined) {
      opts.showStatusChip = Boolean(nextOpts.showStatusChip);
      statusChip.style.display = opts.showStatusChip ? "" : "none";
    }
    if (typeof nextOpts.onHover === "function" || nextOpts.onHover === null) {
      opts.onHover = nextOpts.onHover;
    }
    if (typeof nextOpts.onCameraChange === "function" || nextOpts.onCameraChange === null) {
      opts.onCameraChange = nextOpts.onCameraChange;
    }

    if (cmapChanged) backend.uploadColormap(opts.colormap);
    if (needsSceneRebuild) {
      scene = buildScene(currentRawData, opts);
      backend.uploadScene(scene);
    }
    renderNow();
  }

  /**
   * Render a crisp publication-grade solid-white-background composite snapshot
   * (3D surface + 2D axis/tick/colorbar overlay at high DPI), download if
   * `filename` is provided (unless `download === false`), and return the PNG dataURL.
   */
  function exportPng(filename = "surface_3d.png", dpi = 300, download = true) {
    if (destroyed) return "";
    const baseW = Math.max(640, cssW || 720);
    const baseH = Math.max(440, cssH || 500);
    const rawScale = Math.max(1, (Number(dpi) || 300) / 96);
    const maxDim = backend.maxDim || 4096;
    const capScale = Math.min(rawScale, maxDim / baseW, maxDim / baseH);
    const exportW = Math.max(1, Math.round(baseW * capScale));
    const exportH = Math.max(1, Math.round(baseH * capScale));

    const exportCanvas = document.createElement("canvas");
    exportCanvas.width = exportW;
    exportCanvas.height = exportH;
    const exportCtx = exportCanvas.getContext("2d");

    // Solid white publication backdrop
    exportCtx.fillStyle = "#ffffff";
    exportCtx.fillRect(0, 0, exportW, exportH);

    const pubPalette = getPalette("light", true);
    const exportCam = computeCameraState(camera, baseW, baseH, true);

    if (backend.type === "webgl2") {
      const prevW = surfaceCanvas.width;
      const prevH = surfaceCanvas.height;
      try {
        if (surfaceCanvas.width !== exportW) surfaceCanvas.width = exportW;
        if (surfaceCanvas.height !== exportH) surfaceCanvas.height = exportH;
        const ok = backend.render(scene, exportCam, opts, pubPalette, true);
        if (ok) {
          exportCtx.drawImage(surfaceCanvas, 0, 0, exportW, exportH);
        } else {
          // Context lost mid-export: seamlessly render via 2D painter's fallback
          const tmp2d = createCanvas2DBackend(exportCanvas);
          tmp2d.renderToContext(exportCtx, baseW, baseH, capScale, scene, exportCam, opts, pubPalette, true);
        }
      } finally {
        if (surfaceCanvas.width !== prevW) surfaceCanvas.width = prevW;
        if (surfaceCanvas.height !== prevH) surfaceCanvas.height = prevH;
        // Restore live view immediately before next paint
        renderNow();
      }
    } else {
      backend.renderToContext(exportCtx, baseW, baseH, capScale, scene, exportCam, opts, pubPalette, true);
    }

    // Crisp vector-sharp 2D overlay at full export resolution
    const overlayOffscreen = document.createElement("canvas");
    overlayOffscreen.width = exportW;
    overlayOffscreen.height = exportH;
    const overlayOffCtx = overlayOffscreen.getContext("2d");
    renderOverlay2D(overlayOffCtx, baseW, baseH, capScale, scene, exportCam, opts, pubPalette, null);
    exportCtx.drawImage(overlayOffscreen, 0, 0, exportW, exportH);
    overlayOffscreen.width = 0;
    overlayOffscreen.height = 0;

    const dataUrl = exportCanvas.toDataURL("image/png");
    exportCanvas.width = 0;
    exportCanvas.height = 0;

    const shouldDownload =
      typeof filename === "string" &&
      filename.trim().length > 0 &&
      download !== false &&
      !(typeof download === "object" && download && download.download === false);

    if (shouldDownload && typeof document !== "undefined") {
      const cleanName = /\.png$/i.test(filename.trim()) ? filename.trim() : `${filename.trim()}.png`;
      downloadBase64(cleanName, dataUrl, "image/png").catch(() => {});
    }

    return dataUrl;
  }

  function destroy() {
    if (destroyed) return;
    destroyed = true;
    if (rafId) {
      cancelAnimationFrame(rafId);
      rafId = 0;
    }
    if (animRafId) {
      cancelAnimationFrame(animRafId);
      animRafId = 0;
    }
    if (hoverRafId) {
      cancelAnimationFrame(hoverRafId);
      hoverRafId = 0;
    }
    if (resizeObserver) {
      resizeObserver.disconnect();
      resizeObserver = null;
    } else {
      window.removeEventListener("resize", onWindowResize);
    }

    overlayCanvas.removeEventListener("pointerdown", onPointerDown);
    overlayCanvas.removeEventListener("pointermove", onPointerMove);
    overlayCanvas.removeEventListener("pointerup", onPointerUp);
    overlayCanvas.removeEventListener("pointercancel", onPointerUp);
    overlayCanvas.removeEventListener("pointerleave", onPointerLeave);
    overlayCanvas.removeEventListener("wheel", onWheel);
    overlayCanvas.removeEventListener("dblclick", onDblClick);
    root.removeEventListener("keydown", onKeyDown);
    surfaceCanvas.removeEventListener("webglcontextlost", onContextLost);
    surfaceCanvas.removeEventListener("webglcontextrestored", onContextRestored);

    activePointers.clear();

    // Release 2D overlay and any temporary fallback canvas backing stores
    overlayCanvas.width = 0;
    overlayCanvas.height = 0;
    if (fallbackCanvas) {
      fallbackCanvas.width = 0;
      fallbackCanvas.height = 0;
      fallbackCanvas.remove();
      fallbackCanvas = null;
    }

    const ownsPool = Boolean(poolEntry && webgl2Pool === poolEntry);
    const glHealthy = Boolean(
      backend &&
      backend.type === "webgl2" &&
      typeof backend.isContextLost === "function" &&
      !backend.isContextLost()
    );

    if (ownsPool && glHealthy) {
      // Return healthy pooled WebGL2 canvas & compiled programs to the pool
      surfaceCanvas.remove();
      surfaceCanvas.removeAttribute("style");
      backend.resetForPool();
      poolEntry.inUse = false;
    } else if (ownsPool) {
      // Pooled context was lost or fell back to 2D — evict & fully dispose
      webgl2Pool = null;
      poolEntry.inUse = false;
      disposeWebGL2Resources(surfaceCanvas, webglBackend || (backend?.type === "webgl2" ? backend : null));
    } else if (webglBackend || backend?.type === "webgl2") {
      // Standalone non-pooled WebGL2 backend — delete GL objects, loseContext, shrink canvas
      disposeWebGL2Resources(surfaceCanvas, webglBackend || backend);
    } else {
      backend?.destroy();
      surfaceCanvas.width = 0;
      surfaceCanvas.height = 0;
    }

    // Release large transient references promptly for GC
    currentRawData = null;
    scene = null;
    lastCamState = null;
    hoverState = null;
    pendingHoverCoords = null;

    root.remove();
  }

  return {
    update,
    setColormap,
    setTheme,
    resetCamera,
    setView,
    setCamera,
    getCamera,
    setOptions,
    exportPng,
    resize,
    render: renderNow,
    destroy,
    get backend() {
      return backend.type;
    },
    get element() {
      return root;
    },
  };
}

export default createSurface3D;

/**
 * LuminaDOE — Real-Optical Liquid Glass Engine (Zero Dependencies, ES2022)
 *
 * Procedurally synthesizes physical convex-bevel Snell refraction normal maps
 * onto offscreen canvases and mounts SVG <filter id="liquid-refract"> (with
 * subtle prism RGB chromatic edge dispersion) and <filter id="liquid-pill-refract">
 * into <svg id="optical-defs">.
 *
 * Flat optical interior remains neutral (R=128, G=128) so interior text, ANOVA
 * tables, equations, and plots remain razor sharp while glass bezels exhibit
 * genuine optical lensing.
 *
 * Also drives lightweight rAF-throttled pointermove Fresnel specular tracking
 * (--mx, --my, --specular-active) on hovered glass surfaces.
 */

const STORAGE_KEYS = {
  theme: 'luminadoe.theme',
  glass: 'luminadoe.glassMode',
};

const VALID_MODES = new Set(['optical', 'balanced', 'flat']);
const VALID_THEMES = new Set(['light', 'dark']);

const INTERACTIVE_GLASS_SELECTOR =
  '.glass-panel, .glass-card, .glass-btn, .glass-btn-primary, .glass-nav-item, .glass-pill';

const themeListeners = new Set();
const glassListeners = new Set();

let initialized = false;
let currentTheme = 'light';
let currentGlassMode = 'optical';
let activeHoverEl = null;
let pendingPointer = null;
let rafId = 0;
let pointerMoveHandler = null;
let pointerLeaveHandler = null;

function clamp(v, min, max) {
  return v < min ? min : v > max ? max : v;
}

function smoothstep(edge0, edge1, x) {
  const t = clamp((x - edge0) / (edge1 - edge0), 0, 1);
  return t * t * (3 - 2 * t);
}

/**
 * Signed distance inward from the boundary of a rounded unit square [0,1]x[0,1].
 * Positive inside, 0 on boundary, negative outside.
 */
function roundedBoxInwardSdf(u, v, radius) {
  const half = 0.5 - radius;
  const qx = Math.abs(u - 0.5) - half;
  const qy = Math.abs(v - 0.5) - half;
  const outDist = Math.hypot(Math.max(qx, 0), Math.max(qy, 0));
  const inDist = Math.min(Math.max(qx, qy), 0);
  return -(outDist + inDist - radius);
}

/**
 * Procedurally renders a convex-bevel Snell refraction displacement map
 * (256x256 PNG Data URI) onto an offscreen canvas.
 *
 * Channel encoding:
 *   R = horizontal displacement (128 = 0, >128 = +x, <128 = -x)
 *   G = vertical displacement   (128 = 0, >128 = +y, <128 = -y)
 *   Interior (d >= bevel) is strictly neutral 128 so center remains crystal clear.
 */
export function generateRefractionMapDataUrl({
  size = 256,
  cornerRadius = 0.11,
  bevelWidth = 0.125,
  ior = 1.52,
  curvature = 1.85,
  gain = 2.35,
} = {}) {
  if (typeof document === 'undefined') return '';
  const canvas = document.createElement('canvas');
  canvas.width = size;
  canvas.height = size;
  const ctx = canvas.getContext('2d');
  if (!ctx) return '';

  const img = ctx.createImageData(size, size);
  const data = img.data;
  const eps = 1.0 / size;

  for (let py = 0; py < size; py++) {
    const v = (py + 0.5) / size;
    for (let px = 0; px < size; px++) {
      const u = (px + 0.5) / size;
      const idx = (py * size + px) * 4;

      const d = roundedBoxInwardSdf(u, v, cornerRadius);

      // Flat clear optical interior OR outside rounded corner -> neutral 128
      if (d <= 0 || d >= bevelWidth) {
        data[idx] = 128;
        data[idx + 1] = 128;
        data[idx + 2] = 128;
        data[idx + 3] = 255;
        continue;
      }

      // Compute smooth inward normal via central finite differences on SDF
      const gx =
        roundedBoxInwardSdf(u + eps, v, cornerRadius) -
        roundedBoxInwardSdf(u - eps, v, cornerRadius);
      const gy =
        roundedBoxInwardSdf(u, v + eps, cornerRadius) -
        roundedBoxInwardSdf(u, v - eps, cornerRadius);
      const gLen = Math.hypot(gx, gy);

      if (gLen < 1e-6) {
        data[idx] = 128;
        data[idx + 1] = 128;
        data[idx + 2] = 128;
        data[idx + 3] = 255;
        continue;
      }

      const nx = gx / gLen;
      const ny = gy / gLen;

      // Normalized bevel coordinate: 0 at outer glass rim -> 1 at flat interior
      const t = d / bevelWidth;

      // Smooth outer anti-fringe fade (avoids sampling out-of-bounds pixels)
      const outerTaper = smoothstep(0.0, 0.08, t);
      // C1-continuous fade to zero slope entering the flat interior
      const innerTaper = 1.0 - smoothstep(0.62, 1.0, t);

      // Quarter-circular convex crown-glass profile h(t) = sqrt(1 - (1 - t)^2)
      const oneMinusT = 1.0 - t;
      const height = Math.sqrt(Math.max(0.03, 1.0 - oneMinusT * oneMinusT));
      const slope = (oneMinusT / height) * innerTaper;

      // Snell's Law: n1 * sin(theta_i) = n2 * sin(theta_t)
      const thetaI = Math.atan(slope * curvature);
      const sinThetaT = clamp(Math.sin(thetaI) / ior, -0.999, 0.999);
      const thetaT = Math.asin(sinThetaT);
      const deflection = Math.tan(thetaI - thetaT) * outerTaper * gain;

      const dx = clamp(nx * deflection, -1, 1);
      const dy = clamp(ny * deflection, -1, 1);

      data[idx] = Math.round(128 + dx * 127);
      data[idx + 1] = Math.round(128 + dy * 127);
      data[idx + 2] = 128;
      data[idx + 3] = 255;
    }
  }

  ctx.putImageData(img, 0, 0);
  try {
    return canvas.toDataURL('image/png');
  } catch {
    return '';
  }
}

/**
 * Injects or refreshes <svg id="optical-defs"> with #liquid-refract and
 * #liquid-pill-refract filters backed by the procedural Snell PNG data URIs.
 */
function mountOpticalSvgDefs() {
  if (typeof document === 'undefined') return false;

  const panelMapUrl = generateRefractionMapDataUrl({
    size: 256,
    cornerRadius: 0.11,
    bevelWidth: 0.125,
    ior: 1.52,
    curvature: 1.85,
    gain: 2.35,
  });

  const pillMapUrl = generateRefractionMapDataUrl({
    size: 256,
    cornerRadius: 0.44,
    bevelWidth: 0.28,
    ior: 1.48,
    curvature: 1.55,
    gain: 2.0,
  });

  if (!panelMapUrl || !pillMapUrl) return false;

  const existing = document.getElementById('optical-defs');
  if (existing) existing.remove();

  const SVG_NS = 'http://www.w3.org/2000/svg';
  const XLINK_NS = 'http://www.w3.org/1999/xlink';

  const svg = document.createElementNS(SVG_NS, 'svg');
  svg.setAttribute('id', 'optical-defs');
  svg.setAttribute('aria-hidden', 'true');
  svg.setAttribute('focusable', 'false');
  svg.style.cssText =
    'position:fixed;width:0;height:0;pointer-events:none;overflow:hidden;visibility:hidden;';

  const defs = document.createElementNS(SVG_NS, 'defs');

  // Helper to create an SVG element cleanly
  const el = (tag, attrs = {}) => {
    const node = document.createElementNS(SVG_NS, tag);
    for (const [k, v] of Object.entries(attrs)) {
      node.setAttribute(k, String(v));
    }
    return node;
  };

  // ── Filter 1: #liquid-refract (Fast single-pass convex Snell bevel refraction; chromatic rim via CSS) ──
  const filterPanel = el('filter', {
    id: 'liquid-refract',
    x: '0%',
    y: '0%',
    width: '100%',
    height: '100%',
    'color-interpolation-filters': 'sRGB',
  });

  const feImgPanel = el('feImage', {
    x: '0',
    y: '0',
    width: '100%',
    height: '100%',
    preserveAspectRatio: 'none',
    result: 'dispMap',
  });
  feImgPanel.setAttribute('href', panelMapUrl);
  feImgPanel.setAttributeNS(XLINK_NS, 'xlink:href', panelMapUrl);
  filterPanel.appendChild(feImgPanel);

  filterPanel.appendChild(
    el('feDisplacementMap', {
      in: 'SourceGraphic',
      in2: 'dispMap',
      scale: '12',
      xChannelSelector: 'R',
      yChannelSelector: 'G',
      result: 'refracted',
    })
  );

  defs.appendChild(filterPanel);

  // ── Filter 2: #liquid-pill-refract (Compact floating pills & segmented controls) ──
  const filterPill = el('filter', {
    id: 'liquid-pill-refract',
    x: '0%',
    y: '0%',
    width: '100%',
    height: '100%',
    'color-interpolation-filters': 'sRGB',
  });

  const feImgPill = el('feImage', {
    x: '0',
    y: '0',
    width: '100%',
    height: '100%',
    preserveAspectRatio: 'none',
    result: 'pillMap',
  });
  feImgPill.setAttribute('href', pillMapUrl);
  feImgPill.setAttributeNS(XLINK_NS, 'xlink:href', pillMapUrl);
  filterPill.appendChild(feImgPill);

  filterPill.appendChild(
    el('feDisplacementMap', {
      in: 'SourceGraphic',
      in2: 'pillMap',
      scale: '8.5',
      xChannelSelector: 'R',
      yChannelSelector: 'G',
    })
  );

  defs.appendChild(filterPill);
  svg.appendChild(defs);
  (document.body || document.documentElement).appendChild(svg);

  // Feature-detect SVG url() support inside CSS backdrop-filter (Chromium / WebView2)
  const supportsSvgBackdrop =
    typeof CSS !== 'undefined' &&
    typeof CSS.supports === 'function' &&
    (CSS.supports('backdrop-filter', 'blur(12px) url(#liquid-refract)') ||
      CSS.supports('-webkit-backdrop-filter', 'blur(12px) url(#liquid-refract)'));

  document.documentElement.dataset.opticalSvg = supportsSvgBackdrop ? 'true' : 'false';
  return true;
}

/**
 * Installs a single lightweight rAF-throttled document pointermove tracker
 * that drives --mx / --my Fresnel specular highlights on hovered glass items.
 */
function installFresnelTracker() {
  if (typeof document === 'undefined' || pointerMoveHandler) return;

  const clearActive = () => {
    if (activeHoverEl) {
      activeHoverEl.style.setProperty('--specular-active', '0');
      activeHoverEl = null;
    }
  };

  const flush = () => {
    rafId = 0;
    if (!pendingPointer) return;
    const { x, y, target } = pendingPointer;
    pendingPointer = null;

    if (currentGlassMode === 'flat') {
      clearActive();
      return;
    }

    const hit =
      target && typeof target.closest === 'function'
        ? target.closest(INTERACTIVE_GLASS_SELECTOR)
        : null;

    if (activeHoverEl && activeHoverEl !== hit) {
      activeHoverEl.style.setProperty('--specular-active', '0');
    }

    if (!hit) {
      activeHoverEl = null;
      return;
    }

    activeHoverEl = hit;
    const rect = hit.getBoundingClientRect();
    if (rect.width > 0 && rect.height > 0) {
      const mx = clamp(((x - rect.left) / rect.width) * 100, 0, 100);
      const my = clamp(((y - rect.top) / rect.height) * 100, 0, 100);
      hit.style.setProperty('--mx', `${mx.toFixed(1)}%`);
      hit.style.setProperty('--my', `${my.toFixed(1)}%`);
      hit.style.setProperty('--specular-active', '1');
    }
  };

  pointerMoveHandler = (ev) => {
    pendingPointer = { x: ev.clientX, y: ev.clientY, target: ev.target };
    if (!rafId) {
      rafId = window.requestAnimationFrame(flush);
    }
  };

  pointerLeaveHandler = () => {
    pendingPointer = null;
    if (rafId) {
      window.cancelAnimationFrame(rafId);
      rafId = 0;
    }
    clearActive();
  };

  document.addEventListener('pointermove', pointerMoveHandler, { passive: true });
  document.addEventListener('pointerleave', pointerLeaveHandler, { passive: true });
  window.addEventListener('blur', pointerLeaveHandler, { passive: true });
}

function uninstallFresnelTracker() {
  if (pointerMoveHandler) {
    document.removeEventListener('pointermove', pointerMoveHandler);
    pointerMoveHandler = null;
  }
  if (pointerLeaveHandler) {
    document.removeEventListener('pointerleave', pointerLeaveHandler);
    window.removeEventListener('blur', pointerLeaveHandler);
    pointerLeaveHandler = null;
  }
  if (rafId) {
    window.cancelAnimationFrame(rafId);
    rafId = 0;
  }
  if (activeHoverEl) {
    activeHoverEl.style.setProperty('--specular-active', '0');
    activeHoverEl = null;
  }
}

function safeReadStorage(key) {
  try {
    return window.localStorage.getItem(key);
  } catch {
    return null;
  }
}

function safeWriteStorage(key, value) {
  try {
    window.localStorage.setItem(key, value);
  } catch {
    // Ignore storage quota or private browsing errors
  }
}

/**
 * Sets the active optical glass rendering mode: "optical" | "balanced" | "flat".
 */
export function setGlassMode(mode) {
  const normalized = VALID_MODES.has(mode) ? mode : 'optical';
  currentGlassMode = normalized;
  if (typeof document !== 'undefined') {
    document.documentElement.dataset.glass = normalized;
  }
  safeWriteStorage(STORAGE_KEYS.glass, normalized);

  for (const cb of glassListeners) {
    try {
      cb(normalized);
    } catch (err) {
      console.error('[optical] glassMode listener error:', err);
    }
  }
  if (typeof window !== 'undefined') {
    window.dispatchEvent(
      new CustomEvent('luminadoe:glass-change', { detail: { mode: normalized } })
    );
  }
  return normalized;
}

export function getGlassMode() {
  return currentGlassMode;
}

/**
 * Sets the active color theme: "light" (Crystal Alabaster) | "dark" (Obsidian Sapphire).
 */
export function setTheme(theme) {
  const normalized = VALID_THEMES.has(theme) ? theme : 'light';
  currentTheme = normalized;
  if (typeof document !== 'undefined') {
    document.documentElement.dataset.theme = normalized;
    const metaTheme = document.querySelector('meta[name="theme-color"]');
    if (metaTheme) {
      metaTheme.setAttribute('content', normalized === 'dark' ? '#060b16' : '#eef3fa');
    }
  }
  safeWriteStorage(STORAGE_KEYS.theme, normalized);

  for (const cb of themeListeners) {
    try {
      cb(normalized);
    } catch (err) {
      console.error('[optical] theme listener error:', err);
    }
  }
  if (typeof window !== 'undefined') {
    window.dispatchEvent(
      new CustomEvent('luminadoe:theme-change', { detail: { theme: normalized } })
    );
  }
  return normalized;
}

export function getTheme() {
  return currentTheme;
}

export function onThemeChange(cb) {
  if (typeof cb !== 'function') return () => {};
  themeListeners.add(cb);
  return () => themeListeners.delete(cb);
}

export function onGlassModeChange(cb) {
  if (typeof cb !== 'function') return () => {};
  glassListeners.add(cb);
  return () => glassListeners.delete(cb);
}

/**
 * Initializes the Real-Optical Liquid Glass system:
 *  - Generates & mounts SVG Snell refraction displacement filters (#optical-defs)
 *  - Restores persisted theme & glass mode (defaults: "light" + "optical")
 *  - Installs rAF-throttled dynamic Fresnel specular highlight tracker
 */
export function initOpticalGlass(options = {}) {
  const savedTheme = safeReadStorage(STORAGE_KEYS.theme);
  const savedGlass = safeReadStorage(STORAGE_KEYS.glass);

  const initialTheme =
    options.theme ||
    (VALID_THEMES.has(savedTheme) ? savedTheme : null) ||
    document.documentElement.dataset.theme ||
    'light';

  const initialGlass =
    options.glassMode ||
    (VALID_MODES.has(savedGlass) ? savedGlass : null) ||
    document.documentElement.dataset.glass ||
    'optical';

  if (!initialized) {
    mountOpticalSvgDefs();
    installFresnelTracker();
    initialized = true;
  }

  setTheme(initialTheme);
  setGlassMode(initialGlass);

  return {
    getTheme,
    setTheme,
    getGlassMode,
    setGlassMode,
    onThemeChange,
    onGlassModeChange,
    refreshMaps: mountOpticalSvgDefs,
    destroy() {
      uninstallFresnelTracker();
      const defs = document.getElementById('optical-defs');
      if (defs) defs.remove();
      initialized = false;
    },
  };
}

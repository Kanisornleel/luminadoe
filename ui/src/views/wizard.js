/**
 * LuminaDOE — Design Builder Wizard & Classic Benchmark Samples Gallery
 * Zero dependencies, ES2022.
 *
 * Exports:
 *   - renderWizard(container, ctx)
 */

import { api } from '../api.js';
import { formatNum, getLang, t } from '../i18n.js';
import { openImportModal } from './sheet.js';

let cachedSamples = null;
let samplesLoadError = '';
let activeKind = 'CentralComposite';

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

function factorSymbol(index) {
  let n = index + 1;
  let out = '';
  while (n > 0) {
    n -= 1;
    out = String.fromCharCode(65 + (n % 26)) + out;
    n = Math.floor(n / 26);
  }
  return out;
}

/* ==========================================================================
   Design Family Catalog & Fractional Factorial Resolution Table
   (Matches crates/doe_core/src/designs.rs 100%)
   ========================================================================== */

const DESIGN_FAMILIES = [
  {
    kind: 'CentralComposite',
    badge: 'RSM',
    badgeClass: 'badge-primary',
    titleKey: 'wizard.ccd',
    descKey: 'wizard.ccdDesc',
    minFactors: 2,
    maxFactors: 10,
    allowCategoric: false,
  },
  {
    kind: 'BoxBehnken',
    badge: 'RSM',
    badgeClass: 'badge-violet',
    titleKey: 'wizard.boxBehnken',
    descKey: 'wizard.boxBehnkenDesc',
    minFactors: 3,
    maxFactors: 7,
    allowCategoric: false,
  },
  {
    kind: 'DefinitiveScreening',
    badge: 'DSD',
    badgeClass: 'badge-primary',
    titleKey: 'wizard.dsd',
    descKey: 'wizard.dsdDesc',
    minFactors: 3,
    maxFactors: 12,
    allowCategoric: false,
  },
  {
    kind: 'DOptimal',
    badge: 'D-Opt',
    badgeClass: 'badge-violet',
    titleKey: 'wizard.dOptimal',
    descKey: 'wizard.dOptimalDesc',
    minFactors: 1,
    maxFactors: 12,
    allowCategoric: true,
  },
  {
    kind: 'TwoLevelFactorial',
    badge: '2^k',
    badgeClass: 'badge-good',
    titleKey: 'wizard.twoLevelFactorial',
    descKey: 'wizard.twoLevelDesc',
    minFactors: 1,
    maxFactors: 12,
    allowCategoric: true,
    twoLevelCatOnly: true,
  },
  {
    kind: 'FractionalFactorial',
    badge: '2^(k-p)',
    badgeClass: 'badge-info',
    titleKey: 'wizard.fractionalFactorial',
    descKey: 'wizard.fractionalDesc',
    minFactors: 3,
    maxFactors: 10,
    allowCategoric: true,
    twoLevelCatOnly: true,
  },
  {
    kind: 'PlackettBurman',
    badge: 'PB',
    badgeClass: 'badge-warn',
    titleKey: 'wizard.plackettBurman',
    descKey: 'wizard.plackettBurmanDesc',
    minFactors: 1,
    maxFactors: 23,
    allowCategoric: true,
    twoLevelCatOnly: true,
  },
  {
    kind: 'GeneralFactorial',
    badge: 'Multi',
    badgeClass: 'badge-good',
    titleKey: 'wizard.generalFactorial',
    descKey: 'wizard.generalFactorialDesc',
    minFactors: 1,
    maxFactors: 8,
    allowCategoric: true,
    multiLevel: true,
  },
  {
    kind: 'HistoricalData',
    badge: 'Import / Custom',
    badgeClass: 'badge-neutral',
    titleKey: 'wizard.historical',
    descKey: 'wizard.historicalDesc',
    minFactors: 1,
    maxFactors: 25,
    allowCategoric: true,
  },
];

function formatDesignKind(kind) {
  const map = {
    CentralComposite: bi('Central Composite (CCD)', 'Central Composite (CCD)'),
    BoxBehnken: bi('Box-Behnken (BBD)', 'Box-Behnken (BBD)'),
    DefinitiveScreening: bi('Definitive Screening (DSD)', 'Definitive Screening (DSD)'),
    DOptimal: bi('D-Optimal Custom', 'D-Optimal (กำหนดเอง)'),
    TwoLevelFactorial: bi('2-Level Factorial (2^k)', 'แฟกทอเรียล 2 ระดับ (2^k)'),
    FractionalFactorial: bi('Fractional Factorial', 'แฟกทอเรียลเศษส่วน'),
    PlackettBurman: bi('Plackett-Burman', 'Plackett-Burman'),
    GeneralFactorial: bi('General Factorial', 'แฟกทอเรียลหลายระดับ'),
    HistoricalData: bi('Historical / Custom', 'ข้อมูลกำหนดเอง'),
  };
  return map[kind] || kind || '—';
}

// Exact match to standard_fractional_generators in crates/doe_core/src/designs.rs
const FRACTIONAL_CATALOG = {
  3: [{ p: 1, runs: 4, res: 'III', gen: 'C = AB' }],
  4: [{ p: 1, runs: 8, res: 'IV', gen: 'D = ABC' }],
  5: [
    { p: 1, runs: 16, res: 'V', gen: 'E = ABCD' },
    { p: 2, runs: 8, res: 'III', gen: 'D = AB, E = AC' },
  ],
  6: [
    { p: 1, runs: 32, res: 'VI', gen: 'F = ABCDE' },
    { p: 2, runs: 16, res: 'IV', gen: 'E = ABC, F = BCD' },
    { p: 3, runs: 8, res: 'III', gen: 'D = AB, E = AC, F = BC' },
  ],
  7: [
    { p: 1, runs: 64, res: 'VII', gen: 'G = ABCDEF' },
    { p: 2, runs: 32, res: 'IV', gen: 'F = ABCD, G = ABDE' },
    { p: 3, runs: 16, res: 'IV', gen: 'E = ABC, F = BCD, G = ACD' },
    { p: 4, runs: 8, res: 'III', gen: 'D = AB, E = AC, F = BC, G = ABC' },
  ],
  8: [
    { p: 1, runs: 128, res: 'VIII', gen: 'H = ABCDEFG' },
    { p: 2, runs: 64, res: 'V', gen: 'G = ABCD, H = ABEF' },
    { p: 3, runs: 32, res: 'IV', gen: 'F = ABC, G = ABD, H = BCDE' },
    { p: 4, runs: 16, res: 'IV', gen: 'E = BCD, F = ACD, G = ABC, H = ABD' },
  ],
  9: [
    { p: 1, runs: 256, res: 'IX', gen: 'I = ABCDEFGH' },
    { p: 2, runs: 128, res: 'VI', gen: 'H = ABCDE, I = CDEFG' },
    { p: 3, runs: 64, res: 'IV', gen: 'G = ABC, H = ABDE, I = ACDF' },
    { p: 4, runs: 32, res: 'IV', gen: 'F = BCDE, G = ACDE, H = ABDE, I = ABCE' },
    { p: 5, runs: 16, res: 'III', gen: 'E = ABC, F = BCD, G = ACD, H = ABD, I = ABCD' },
  ],
  10: [
    { p: 1, runs: 512, res: 'X', gen: 'J = ABCDEFGHI' },
    { p: 2, runs: 256, res: 'VI', gen: 'I = ABCDEF, J = CDEFGH' },
    { p: 3, runs: 128, res: 'V', gen: 'H = ABCD, I = ABEF, J = ACEG' },
    { p: 4, runs: 64, res: 'IV', gen: 'G = BCDF, H = ACDF, I = ABDE, J = ABCE' },
    { p: 5, runs: 32, res: 'IV', gen: 'F = ABCD, G = ABCE, H = ABDE, I = ACDE, J = BCDE' },
    { p: 6, runs: 16, res: 'III', gen: 'E = AB, F = AC, G = BC, H = AD, I = BCD, J = ABCD' },
  ],
};

const BBD_EDGE_COUNTS = { 3: 12, 4: 24, 5: 40, 6: 48, 7: 56 };
const BBD_VALID_BLOCKS = { 3: [1], 4: [1, 3], 5: [1, 2], 6: [1, 2], 7: [1, 2] };
const PB_SIZES = [12, 16, 20, 24];

function createDefaultDrafts() {
  return {
    CentralComposite: {
      name: 'Central Composite RSM Study',
      factors: [
        { name: 'Time', units: 'min', type: 'Numeric', low: 80, high: 90, levelsStr: '' },
        { name: 'Temperature', units: '°C', type: 'Numeric', low: 170, high: 180, levelsStr: '' },
      ],
      responses: [{ name: 'Yield', units: '%' }],
      alpha_mode: 'Rotatable',
      custom_alpha: 1.4142,
      half_fraction: false,
      center_points_factorial: 5,
      center_points_axial: 0,
      blocks: 1,
      randomize: false,
      seed: 42,
    },
    BoxBehnken: {
      name: 'Box-Behnken RSM Study',
      factors: [
        { name: 'Temperature', units: '°C', type: 'Numeric', low: 60, high: 90, levelsStr: '' },
        { name: 'Time', units: 'min', type: 'Numeric', low: 20, high: 50, levelsStr: '' },
        { name: 'Catalyst', units: 'wt%', type: 'Numeric', low: 1.0, high: 2.5, levelsStr: '' },
      ],
      responses: [{ name: 'Conversion', units: '%' }],
      center_points: 3,
      blocks: 1,
      randomize: false,
      seed: 42,
    },
    DefinitiveScreening: {
      name: 'Definitive Screening Study',
      factors: [
        { name: 'Temperature', units: '°C', type: 'Numeric', low: 60, high: 90, levelsStr: '' },
        { name: 'pH', units: '', type: 'Numeric', low: 5.5, high: 7.5, levelsStr: '' },
        { name: 'Agitation', units: 'rpm', type: 'Numeric', low: 200, high: 400, levelsStr: '' },
        { name: 'Feed Rate', units: 'mL/min', type: 'Numeric', low: 2, high: 8, levelsStr: '' },
        { name: 'Dissolved O2', units: '%', type: 'Numeric', low: 20, high: 60, levelsStr: '' },
      ],
      responses: [{ name: 'Yield', units: '%' }],
      extra_center_points: 0,
      blocks: 1,
      randomize: false,
      seed: 42,
    },
    DOptimal: {
      name: 'D-Optimal Custom Study',
      factors: [
        { name: 'Temperature', units: '°C', type: 'Numeric', low: 120, high: 180, levelsStr: 'Low, High' },
        { name: 'Pressure', units: 'bar', type: 'Numeric', low: 2, high: 6, levelsStr: 'Low, High' },
        { name: 'Time', units: 'min', type: 'Numeric', low: 30, high: 90, levelsStr: 'Low, High' },
      ],
      responses: [{ name: 'Yield', units: '%' }],
      model_order: 'Quadratic',
      num_runs: 15,
      _num_runs_manual: false,
      center_points: 0,
      num_starts: 16,
      randomize: false,
      seed: 42,
    },
    TwoLevelFactorial: {
      name: '2-Level Factorial Study',
      factors: [
        { name: 'Temperature', units: '°C', type: 'Numeric', low: 120, high: 160, levelsStr: 'Low, High' },
        { name: 'Pressure', units: 'bar', type: 'Numeric', low: 2, high: 5, levelsStr: 'Low, High' },
        { name: 'Catalyst', units: '', type: 'Categoric', low: 0, high: 1, levelsStr: 'Type A, Type B' },
      ],
      responses: [{ name: 'Yield', units: '%' }],
      center_points_per_block: 3,
      replicates: 1,
      num_blocks: 1,
      randomize: false,
      seed: 42,
    },
    FractionalFactorial: {
      name: '2^(4-1) Fractional Screening',
      factors: [
        { name: 'Temperature', units: '°C', type: 'Numeric', low: 100, high: 150, levelsStr: 'Low, High' },
        { name: 'Pressure', units: 'bar', type: 'Numeric', low: 1, high: 4, levelsStr: 'Low, High' },
        { name: 'Concentration', units: '%', type: 'Numeric', low: 5, high: 15, levelsStr: 'Low, High' },
        { name: 'Stir Speed', units: 'rpm', type: 'Numeric', low: 200, high: 500, levelsStr: 'Low, High' },
      ],
      responses: [{ name: 'Filtration Rate', units: 'L/h' }],
      fraction_p: 1,
      custom_generators_str: '',
      center_points: 2,
      replicates: 1,
      randomize: false,
      seed: 42,
    },
    PlackettBurman: {
      name: 'Plackett-Burman Screening',
      factors: [
        { name: 'Temperature', units: '°C', type: 'Numeric', low: 50, high: 80, levelsStr: 'Low, High' },
        { name: 'pH', units: '', type: 'Numeric', low: 5.5, high: 7.5, levelsStr: 'Low, High' },
        { name: 'Agitation', units: 'rpm', type: 'Numeric', low: 150, high: 350, levelsStr: 'Low, High' },
        { name: 'Feed Rate', units: 'mL/min', type: 'Numeric', low: 2, high: 8, levelsStr: 'Low, High' },
        { name: 'Solvent', units: '', type: 'Categoric', low: 0, high: 1, levelsStr: 'Ethanol, Methanol' },
      ],
      responses: [{ name: 'Purity', units: '%' }],
      num_runs: 12,
      center_points: 2,
      replicates: 1,
      randomize: false,
      seed: 42,
    },
    GeneralFactorial: {
      name: 'Multilevel General Factorial',
      factors: [
        { name: 'RF Power', units: 'W', type: 'Categoric', low: 160, high: 220, levelsStr: '160, 180, 200, 220' },
        { name: 'Gas Flow', units: 'sccm', type: 'Numeric', low: 20, high: 60, levelsStr: '20, 40, 60' },
      ],
      responses: [{ name: 'Etch Rate', units: 'Å/min' }],
      replicates: 2,
      num_blocks: 1,
      randomize: false,
      seed: 42,
    },
    HistoricalData: {
      name: 'Custom Historical Study',
      factors: [
        { name: 'Factor A', units: '', type: 'Numeric', low: 10, high: 50, levelsStr: 'L1, L2' },
        { name: 'Factor B', units: '', type: 'Numeric', low: 100, high: 200, levelsStr: 'L1, L2' },
      ],
      responses: [{ name: 'Response 1', units: '' }],
      initial_rows: 8,
      notes: '',
    },
  };
}

const drafts = createDefaultDrafts();

/* ==========================================================================
   Live Design Estimation Helpers
   ========================================================================== */

function computeDsdConferenceOrder(k) {
  return k <= 4 ? 4 : k % 2 === 0 ? k : k + 1;
}

function computeDOptimalParamCount(factors, modelOrder) {
  const list = Array.isArray(factors) ? factors : [];
  const dfs = list.map((f) => {
    if (f?.type === 'Categoric') {
      const unique = Array.from(
        new Set(
          String(f.levelsStr || '')
            .split(',')
            .map((s) => s.trim())
            .filter(Boolean)
        )
      );
      return Math.max(1, unique.length - 1);
    }
    return 1;
  });

  // Intercept + main effects
  let p = 1 + dfs.reduce((a, b) => a + b, 0);
  if (modelOrder === 'Linear') return p;

  // 2-factor interactions
  for (let i = 0; i < dfs.length; i++) {
    for (let j = i + 1; j < dfs.length; j++) {
      p += dfs[i] * dfs[j];
    }
  }
  if (modelOrder === '2FI') return p;

  // Pure quadratic terms for numeric factors only
  for (let i = 0; i < list.length; i++) {
    if (list[i]?.type !== 'Categoric') {
      p += 1;
    }
  }
  return p;
}

function computePreviewStats(kind, d) {
  const k = d.factors.length;
  if (kind === 'CentralComposite') {
    const useHalf = Boolean(d.half_fraction && k >= 5);
    const nf = 1 << (useHalf ? k - 1 : k);
    const na = 2 * k;
    const nc = (Number(d.center_points_factorial) || 0) + (Number(d.center_points_axial) || 0);
    const total = nf + na + nc;
    let alpha = 1.0;
    switch (d.alpha_mode) {
      case 'FaceCentered':
        alpha = 1.0;
        break;
      case 'Spherical':
        alpha = Math.sqrt(k);
        break;
      case 'OrthogonalQuadratic':
        alpha = Math.sqrt(0.5 * (Math.sqrt(nf * total) - nf));
        break;
      case 'Custom':
        alpha = Number(d.custom_alpha) || 1.0;
        break;
      default:
        alpha = Math.pow(nf, 0.25);
        break;
    }
    return {
      runs: total,
      detail: `${nf} fact + ${na} axial + ${nc} center · α = ${formatNum(alpha, 4)}`,
    };
  }
  if (kind === 'BoxBehnken') {
    const edge = BBD_EDGE_COUNTS[k] || 0;
    const nc = Number(d.center_points) || 0;
    return {
      runs: edge + nc,
      detail: `${edge} edge + ${nc} center · ${d.blocks} ${bi('block(s)', 'บล็อก')}`,
    };
  }
  if (kind === 'DefinitiveScreening') {
    const m = computeDsdConferenceOrder(k);
    const extra = Math.min(10, Math.max(0, Math.round(Number(d.extra_center_points) || 0)));
    const totalCenters = 1 + extra;
    const total = 2 * m + totalCenters;
    const blocks = Number(d.blocks) === 2 ? 2 : 1;
    return {
      runs: total,
      detail: `2×${m} edge + ${totalCenters} center (C_${m}) · ${blocks} ${bi('block(s)', 'บล็อก')}`,
    };
  }
  if (kind === 'DOptimal') {
    const order = d.model_order || 'Quadratic';
    const p = computeDOptimalParamCount(d.factors, order);
    const n = Math.max(0, Math.round(Number(d.num_runs) || 0));
    const cp = Math.max(0, Math.round(Number(d.center_points) || 0));
    const starts = Math.min(40, Math.max(4, Math.round(Number(d.num_starts) || 16)));
    const warn = n < p ? ` · ⚠ N < p (${p})` : '';
    return {
      runs: n,
      detail: `${order} (p = ${p})${cp > 0 ? ` · ${cp} center` : ''} · ${starts} ${bi('starts', 'รอบสุ่ม')}${warn}`,
    };
  }
  if (kind === 'TwoLevelFactorial') {
    const base = 1 << k;
    const reps = Math.max(1, Number(d.replicates) || 1);
    const blocks = Math.max(1, Number(d.num_blocks) || 1);
    const cp = Math.max(0, Number(d.center_points_per_block) || 0);
    const total = base * reps + cp * blocks;
    return {
      runs: total,
      detail: `2^${k} × ${reps} + ${cp * blocks} center · ${blocks} ${bi('block(s)', 'บล็อก')}`,
    };
  }
  if (kind === 'FractionalFactorial') {
    const customList = String(d.custom_generators_str || '')
      .split(',')
      .map((s) => s.trim())
      .filter(Boolean);
    const catalog = FRACTIONAL_CATALOG[k] || [];
    const p = customList.length > 0 ? customList.length : Number(d.fraction_p) || 1;
    const entry = catalog.find((e) => e.p === p) || catalog[0];
    const baseRuns = 1 << Math.max(1, k - p);
    const reps = Math.max(1, Number(d.replicates) || 1);
    const cp = Math.max(0, Number(d.center_points) || 0);
    const total = baseRuns * reps + cp;
    const resStr =
      customList.length > 0
        ? bi('Custom generators', 'Generators กำหนดเอง')
        : entry
          ? `Res ${entry.res} (${entry.gen})`
          : '';
    return {
      runs: total,
      detail: `2^(${k}-${p}) × ${reps} + ${cp} center${resStr ? ` · ${resStr}` : ''}`,
    };
  }
  if (kind === 'PlackettBurman') {
    const n = Number(d.num_runs) || 12;
    const reps = Math.max(1, Number(d.replicates) || 1);
    const cp = Math.max(0, Number(d.center_points) || 0);
    return {
      runs: n * reps + cp,
      detail: `PB-${n} × ${reps} + ${cp} center (${bi(`max ${n - 1} factors`, `สูงสุด ${n - 1} ปัจจัย`)})`,
    };
  }
  if (kind === 'GeneralFactorial') {
    let prod = 1;
    for (const f of d.factors) {
      const lvls = String(f.levelsStr || '')
        .split(',')
        .map((s) => s.trim())
        .filter(Boolean);
      prod *= Math.max(1, lvls.length);
    }
    const reps = Math.max(1, Number(d.replicates) || 1);
    return {
      runs: prod * reps,
      detail: `${prod} ${bi('combinations', 'ชุดผสม')} × ${reps} ${bi('rep(s)', 'ซ้ำ')}`,
    };
  }
  const initRows = Math.max(1, Number(d.initial_rows) || 8);
  return {
    runs: initRows,
    detail: bi(`${initRows} blank custom runs`, `ตารางว่าง ${initRows} แถว`),
  };
}

function buildDesignPayload(kind, d) {
  const family = DESIGN_FAMILIES.find((f) => f.kind === kind);
  const name = String(d.name || '').trim() || kind;
  const responses = d.responses.map((r, idx) => ({
    id: `R${idx + 1}`,
    name: String(r.name || '').trim() || `Response ${idx + 1}`,
    units: String(r.units || '').trim(),
  }));

  if (responses.length === 0) {
    throw new Error(bi('Add at least 1 response variable.', 'กรุณาเพิ่มตัวแปรผลตอบสนองอย่างน้อย 1 ตัว'));
  }

  // GeneralFactorial uses GeneralFactorSpec { id, name, units, type, levels: [...] }
  if (kind === 'GeneralFactorial') {
    const factors = d.factors.map((f, idx) => {
      const id = factorSymbol(idx);
      const fname = String(f.name || '').trim() || `Factor ${id}`;
      const units = String(f.units || '').trim();
      const rawLevels = String(f.levelsStr || '')
        .split(',')
        .map((s) => s.trim())
        .filter(Boolean);
      if (rawLevels.length < 2) {
        throw new Error(
          bi(
            `Factor ${id} (${fname}) must have at least 2 comma-separated levels.`,
            `ปัจจัย ${id} (${fname}) ต้องมีอย่างน้อย 2 ระดับ (คั่นด้วยจุลภาค)`
          )
        );
      }
      if (f.type === 'Numeric') {
        const nums = rawLevels.map((lv) => Number(lv));
        if (nums.some((n) => !Number.isFinite(n))) {
          throw new Error(
            bi(
              `Numeric factor ${id} (${fname}) contains a non-numeric level.`,
              `ปัจจัยตัวเลข ${id} (${fname}) มีระดับค่าที่ไม่ใช่ตัวเลข`
            )
          );
        }
        return { id, name: fname, units, type: 'Numeric', levels: nums };
      }
      return { id, name: fname, units, type: 'Categoric', levels: rawLevels };
    });

    return {
      name,
      factors,
      responses,
      replicates: Math.max(1, Number(d.replicates) || 1),
      num_blocks: Math.max(1, Number(d.num_blocks) || 1),
      randomize: Boolean(d.randomize),
      seed: Math.max(0, Math.round(Number(d.seed) || 42)),
    };
  }

  // Standard FactorDef array for all other 6 design types
  const factors = d.factors.map((f, idx) => {
    const id = factorSymbol(idx);
    const fname = String(f.name || '').trim() || `Factor ${id}`;
    const units = String(f.units || '').trim();
    const isCat = family?.allowCategoric && f.type === 'Categoric';

    if (isCat) {
      const levels = String(f.levelsStr || '')
        .split(',')
        .map((s) => s.trim())
        .filter(Boolean);
      const uniqueLevels = Array.from(new Set(levels));
      if (family?.twoLevelCatOnly && uniqueLevels.length !== 2) {
        throw new Error(
          bi(
            `Categoric factor ${id} (${fname}) must have exactly 2 distinct levels (e.g. "Low, High").`,
            `ปัจจัยเชิงกลุ่ม ${id} (${fname}) สำหรับแผน 2 ระดับต้องมี 2 ระดับพอดี (เช่น "A, B")`
          )
        );
      }
      if (uniqueLevels.length < 2) {
        throw new Error(
          bi(
            `Categoric factor ${id} (${fname}) must have at least 2 distinct levels.`,
            `ปัจจัยเชิงกลุ่ม ${id} (${fname}) ต้องมีอย่างน้อย 2 ระดับที่ไม่ซ้ำกัน`
          )
        );
      }
      return { id, name: fname, units, type: 'Categoric', levels: uniqueLevels };
    }

    const low = Number(f.low);
    const high = Number(f.high);
    if (!Number.isFinite(low) || !Number.isFinite(high)) {
      throw new Error(
        bi(
          `Factor ${id} (${fname}) requires finite Low and High numbers.`,
          `ปัจจัย ${id} (${fname}) ต้องระบุค่าต่ำสุดและสูงสุดเป็นตัวเลข`
        )
      );
    }
    if (kind !== 'HistoricalData' && low >= high) {
      throw new Error(
        bi(
          `Factor ${id} (${fname}): Low (${low}) must be less than High (${high}).`,
          `ปัจจัย ${id} (${fname}): ค่าต่ำสุด (${low}) ต้องน้อยกว่าค่าสูงสุด (${high})`
        )
      );
    }
    if (kind === 'HistoricalData' && low > high) {
      throw new Error(
        bi(
          `Factor ${id} (${fname}): Low (${low}) cannot exceed High (${high}).`,
          `ปัจจัย ${id} (${fname}): ค่าต่ำสุด (${low}) ต้องไม่มากกว่าค่าสูงสุด (${high})`
        )
      );
    }
    return { id, name: fname, units, type: 'Numeric', low, high };
  });

  switch (kind) {
    case 'CentralComposite': {
      const params = {
        name,
        factors,
        responses,
        alpha_mode: d.alpha_mode || 'Rotatable',
        half_fraction: Boolean(d.half_fraction && factors.length >= 5),
        center_points_factorial: Math.max(0, Math.round(Number(d.center_points_factorial) || 0)),
        center_points_axial: Math.max(0, Math.round(Number(d.center_points_axial) || 0)),
        blocks: Number(d.blocks) === 2 ? 2 : 1,
        randomize: Boolean(d.randomize),
        seed: Math.max(0, Math.round(Number(d.seed) || 42)),
      };
      if (params.alpha_mode === 'Custom') {
        const ca = Number(d.custom_alpha);
        if (!Number.isFinite(ca) || ca <= 0) {
          throw new Error(bi('Custom α must be a positive number.', 'ค่า α กำหนดเองต้องมากกว่า 0'));
        }
        params.custom_alpha = ca;
      }
      return params;
    }

    case 'BoxBehnken': {
      const validBlocks = BBD_VALID_BLOCKS[factors.length] || [1];
      const blocks = validBlocks.includes(Number(d.blocks)) ? Number(d.blocks) : 1;
      return {
        name,
        factors,
        responses,
        center_points: Math.max(0, Math.round(Number(d.center_points) || 0)),
        blocks,
        randomize: Boolean(d.randomize),
        seed: Math.max(0, Math.round(Number(d.seed) || 42)),
      };
    }

    case 'DefinitiveScreening': {
      const extraCenterPoints = Math.min(
        10,
        Math.max(0, Math.round(Number(d.extra_center_points) || 0))
      );
      const blocks = Number(d.blocks) === 2 ? 2 : 1;
      return {
        name,
        factors,
        responses,
        extra_center_points: extraCenterPoints,
        blocks,
        randomize: Boolean(d.randomize),
        seed: Math.max(0, Math.round(Number(d.seed) || 42)),
      };
    }

    case 'DOptimal': {
      const modelOrder = ['Linear', '2FI', 'Quadratic'].includes(d.model_order)
        ? d.model_order
        : 'Quadratic';
      const p = computeDOptimalParamCount(d.factors, modelOrder);
      const numRuns = Math.round(Number(d.num_runs) || 0);
      if (!Number.isFinite(numRuns) || numRuns < p) {
        throw new Error(
          bi(
            `Target Runs (N = ${numRuns}) must be at least the number of model parameters p = ${p} (recommended: ${p + 5}).`,
            `จำนวนการทดลอง (N = ${numRuns}) ต้องไม่น้อยกว่าจำนวนพารามิเตอร์ของแบบจำลอง p = ${p} (แนะนำ: ${p + 5})`
          )
        );
      }
      if (numRuns > 500) {
        throw new Error(
          bi(
            'D-Optimal design supports at most 500 runs.',
            'แผน D-Optimal รองรับสูงสุด 500 การทดลอง'
          )
        );
      }
      const centerPoints = Math.min(10, Math.max(0, Math.round(Number(d.center_points) || 0)));
      if (centerPoints > numRuns) {
        throw new Error(
          bi(
            `Center Points (${centerPoints}) cannot exceed Target Runs (${numRuns}).`,
            `จำนวนจุดศูนย์กลาง (${centerPoints}) ต้องไม่เกินจำนวนการทดลอง (${numRuns})`
          )
        );
      }
      const hasNumeric = factors.some((f) => f.type === 'Numeric');
      if (centerPoints > 0 && !hasNumeric) {
        throw new Error(
          bi(
            'Center Points require at least one numeric factor.',
            'การกำหนดจุดศูนย์กลางต้องมีปัจจัยเชิงตัวเลขอย่างน้อย 1 ปัจจัย'
          )
        );
      }
      const numStarts = Math.min(40, Math.max(4, Math.round(Number(d.num_starts) || 16)));
      return {
        name,
        factors,
        responses,
        model_order: modelOrder,
        num_runs: numRuns,
        center_points: centerPoints,
        num_starts: numStarts,
        randomize: Boolean(d.randomize),
        seed: Math.max(0, Math.round(Number(d.seed) || 42)),
      };
    }

    case 'TwoLevelFactorial':
      return {
        name,
        factors,
        responses,
        center_points_per_block: Math.max(0, Math.round(Number(d.center_points_per_block) || 0)),
        replicates: Math.max(1, Math.round(Number(d.replicates) || 1)),
        num_blocks: Math.max(1, Math.round(Number(d.num_blocks) || 1)),
        randomize: Boolean(d.randomize),
        seed: Math.max(0, Math.round(Number(d.seed) || 42)),
      };

    case 'FractionalFactorial': {
      const customGens = String(d.custom_generators_str || '')
        .split(',')
        .map((s) => s.trim())
        .filter(Boolean);
      const params = {
        name,
        factors,
        responses,
        fraction_p: customGens.length > 0 ? customGens.length : Math.max(1, Number(d.fraction_p) || 1),
        center_points: Math.max(0, Math.round(Number(d.center_points) || 0)),
        replicates: Math.max(1, Math.round(Number(d.replicates) || 1)),
        randomize: Boolean(d.randomize),
        seed: Math.max(0, Math.round(Number(d.seed) || 42)),
      };
      if (customGens.length > 0) {
        params.custom_generators = customGens;
      }
      return params;
    }

    case 'PlackettBurman': {
      const numRuns = Number(d.num_runs) || 12;
      if (factors.length >= numRuns) {
        throw new Error(
          bi(
            `${numRuns}-run Plackett-Burman supports at most ${numRuns - 1} factors.`,
            `Plackett-Burman ${numRuns} แถว รองรับปัจจัยได้สูงสุด ${numRuns - 1} ปัจจัย`
          )
        );
      }
      return {
        name,
        factors,
        responses,
        num_runs: numRuns,
        center_points: Math.max(0, Math.round(Number(d.center_points) || 0)),
        replicates: Math.max(1, Math.round(Number(d.replicates) || 1)),
        randomize: Boolean(d.randomize),
        seed: Math.max(0, Math.round(Number(d.seed) || 42)),
      };
    }

    case 'HistoricalData': {
      const rowCount = Math.min(500, Math.max(1, Math.round(Number(d.initial_rows) || 8)));
      const rows = Array.from({ length: rowCount }, (_, i) => ({
        std_order: i + 1,
        run_order: i + 1,
        block: 1,
        point_type: 'Custom',
        factors: factors.map((f) =>
          f.type === 'Numeric' ? 0.5 * (f.low + f.high) : f.levels[0]
        ),
        responses: responses.map(() => null),
        ignored: false,
        note: '',
      }));
      return {
        name,
        factors,
        responses,
        rows,
        notes: String(d.notes || ''),
      };
    }

    default:
      throw new Error(`Unsupported design kind: ${kind}`);
  }
}

/* ==========================================================================
   Main Export: renderWizard(container, ctx)
   ========================================================================== */

export function renderWizard(container, ctx) {
  let disposed = false;
  let building = false;
  let loadingSampleId = null;
  let builderError = '';

  async function ensureSamplesLoaded() {
    if (cachedSamples) return;
    try {
      samplesLoadError = '';
      const list = await api.listSamples();
      if (Array.isArray(list)) {
        cachedSamples = list;
      }
    } catch (err) {
      samplesLoadError = err?.message || String(err);
    }
    if (!disposed && container.isConnected) {
      render();
    }
  }

  async function handleLoadSample(sampleId, targetNode = 'sheet') {
    if (loadingSampleId) return;
    loadingSampleId = sampleId;
    render();
    try {
      const table = await api.loadSample(sampleId);
      await Promise.resolve(ctx.setDesign?.(table));
      ctx.toast?.(
        bi(
          `Loaded sample "${table.name}" (${table.rows.length} runs).`,
          `โหลดชุดข้อมูลตัวอย่าง "${table.name}" (${table.rows.length} แถว) เรียบร้อยแล้ว`
        ),
        'good'
      );
      if (targetNode === 'analysis') {
        ctx.navigate?.('analysis', { responseIdx: 0 });
      } else {
        ctx.navigate?.('sheet');
      }
    } catch (err) {
      ctx.toast?.(err?.message || String(err), 'error');
      loadingSampleId = null;
      if (!disposed && container.isConnected) render();
    }
  }

  async function handleBuildDesign() {
    if (building) return;
    builderError = '';
    const d = drafts[activeKind];
    let params;
    try {
      params = buildDesignPayload(activeKind, d);
    } catch (validationErr) {
      builderError = validationErr?.message || String(validationErr);
      render();
      return;
    }

    building = true;
    render();
    try {
      const table = await api.generateDesign(activeKind, params);
      await Promise.resolve(ctx.setDesign?.(table));
      ctx.toast?.(
        t('wizard.designCreated', { name: table.name, runs: table.rows.length }),
        'good'
      );
      ctx.navigate?.('sheet');
    } catch (err) {
      builderError = err?.message || String(err);
      building = false;
      if (!disposed && container.isConnected) render();
    }
  }

  function renderSampleGalleryHtml() {
    if (!cachedSamples && !samplesLoadError) {
      return `
        <div class="flex items-center gap-2 p-4 text-xs text-muted">
          <span class="loading-spinner"></span>
          <span>${escapeHtml(t('common.loading'))}</span>
        </div>
      `;
    }
    if (samplesLoadError && !cachedSamples) {
      return `
        <div class="alert-warning">
          <span class="alert-icon">⚠️</span>
          <div class="alert-content flex items-center justify-between gap-3 flex-wrap">
            <span>${escapeHtml(samplesLoadError)}</span>
            <button type="button" class="glass-btn glass-btn-sm" data-action="retry-samples">
              ${escapeHtml(t('common.refresh'))}
            </button>
          </div>
        </div>
      `;
    }

    const lang = getLang();
    return `
      <div style="display:grid;grid-template-columns:repeat(auto-fill,minmax(265px,1fr));gap:10px;">
        ${(cachedSamples || [])
          .map((s) => {
            const title = lang === 'th' ? s.title_th || s.title : s.title_en || s.title;
            const desc =
              lang === 'th'
                ? s.description_th || s.description_en
                : s.description_en || s.description_th;
            const isLoading = loadingSampleId === s.id;
            const badgeClass =
              s.kind === 'CentralComposite' || s.kind === 'DefinitiveScreening'
                ? 'badge-primary'
                : s.kind === 'BoxBehnken' || s.kind === 'DOptimal'
                  ? 'badge-violet'
                  : s.kind === 'GeneralFactorial'
                    ? 'badge-warn'
                    : 'badge-good';
            return `
              <div
                class="glass-card interactive design-type-card"
                role="button"
                tabindex="0"
                data-sample-card="${escapeHtml(s.id)}"
                style="justify-content:space-between;gap:8px;"
              >
                <div class="flex-col gap-1">
                  <div class="flex items-center justify-between gap-2">
                    <span class="glass-badge ${badgeClass}">${escapeHtml(formatDesignKind(s.kind))}</span>
                    <span class="text-xs text-muted mono">${s.runs} ${escapeHtml(bi('runs', 'แถว'))}</span>
                  </div>
                  <div style="font-weight:700;font-size:var(--text-sm);color:var(--text-primary);margin-top:2px;">
                    ${escapeHtml(title)}
                  </div>
                  <div class="text-xs text-muted" style="line-height:1.45;">
                    ${escapeHtml(desc)}
                  </div>
                </div>
                <div class="flex items-center justify-between gap-2 mt-2" style="padding-top:6px;border-top:1px solid var(--glass-border-base);">
                  <div class="flex items-center gap-1 flex-wrap">
                    <span class="glass-badge badge-neutral">${escapeHtml(t('app.factorsCount', { count: s.factors }))}</span>
                    <span class="glass-badge badge-neutral">${escapeHtml(t('app.responsesCount', { count: s.responses }))}</span>
                  </div>
                  <div class="flex items-center gap-1">
                    <button
                      type="button"
                      class="glass-btn glass-btn-sm"
                      data-sample-analyze="${escapeHtml(s.id)}"
                      ${isLoading ? 'disabled' : ''}
                    >
                      ${escapeHtml(bi('Analyze', 'วิเคราะห์'))}
                    </button>
                    <button
                      type="button"
                      class="glass-btn-primary glass-btn-sm"
                      data-sample-load="${escapeHtml(s.id)}"
                      ${isLoading ? 'disabled' : ''}
                    >
                      ${isLoading ? '<span class="loading-spinner"></span>' : escapeHtml(t('wizard.loadSample'))}
                    </button>
                  </div>
                </div>
              </div>
            `;
          })
          .join('')}
      </div>
    `;
  }

  function renderOptionsHtml(kind, d) {
    const k = d.factors.length;

    if (kind === 'CentralComposite') {
      const canHalf = k >= 5;
      return `
        <div class="form-grid">
          <div class="form-field">
            <label class="form-label">${escapeHtml(t('wizard.alphaMode'))}</label>
            <select class="glass-select" data-opt="alpha_mode">
              <option value="Rotatable" ${d.alpha_mode === 'Rotatable' ? 'selected' : ''}>${escapeHtml(t('wizard.rotatable'))}</option>
              <option value="FaceCentered" ${d.alpha_mode === 'FaceCentered' ? 'selected' : ''}>${escapeHtml(t('wizard.faceCentered'))}</option>
              <option value="Spherical" ${d.alpha_mode === 'Spherical' ? 'selected' : ''}>${escapeHtml(t('wizard.spherical'))}</option>
              <option value="OrthogonalQuadratic" ${d.alpha_mode === 'OrthogonalQuadratic' ? 'selected' : ''}>${escapeHtml(t('wizard.orthogonalQuadratic'))}</option>
              <option value="Custom" ${d.alpha_mode === 'Custom' ? 'selected' : ''}>${escapeHtml(t('wizard.customAlpha'))}</option>
            </select>
          </div>

          ${
            d.alpha_mode === 'Custom'
              ? `
                <div class="form-field">
                  <label class="form-label">${escapeHtml(t('wizard.customAlpha'))}</label>
                  <input type="number" step="0.001" min="0.01" class="glass-input num" data-opt="custom_alpha" value="${escapeHtml(d.custom_alpha)}" />
                </div>
              `
              : ''
          }

          <div class="form-field">
            <label class="form-label">${escapeHtml(t('wizard.centerPointsFactorial'))}</label>
            <input type="number" min="0" max="50" step="1" class="glass-input num" data-opt="center_points_factorial" value="${escapeHtml(d.center_points_factorial)}" />
          </div>

          <div class="form-field">
            <label class="form-label">${escapeHtml(t('wizard.centerPointsAxial'))}</label>
            <input type="number" min="0" max="50" step="1" class="glass-input num" data-opt="center_points_axial" value="${escapeHtml(d.center_points_axial)}" />
          </div>

          <div class="form-field">
            <label class="form-label">${escapeHtml(t('wizard.blocks'))}</label>
            <select class="glass-select" data-opt="blocks">
              <option value="1" ${Number(d.blocks) === 1 ? 'selected' : ''}>1 (${escapeHtml(bi('Unblocked', 'ไม่แบ่งบล็อก'))})</option>
              <option value="2" ${Number(d.blocks) === 2 ? 'selected' : ''}>2 (${escapeHtml(bi('Factorial vs Axial', 'แยกบล็อก Factorial / Axial'))})</option>
            </select>
          </div>

          <div class="form-field">
            <label class="form-label">${escapeHtml(t('wizard.halfFraction'))}</label>
            <label class="flex items-center gap-2" style="min-height:33px;">
              <input type="checkbox" data-opt-bool="half_fraction" ${d.half_fraction && canHalf ? 'checked' : ''} ${canHalf ? '' : 'disabled'} />
              <span class="text-xs ${canHalf ? '' : 'text-muted'}">
                ${escapeHtml(
                  canHalf
                    ? `2^(${k}-1) ${bi('Resolution V cube', 'Resolution V')}`
                    : bi('Requires ≥ 5 factors', 'ต้องมี ≥ 5 ปัจจัย')
                )}
              </span>
            </label>
          </div>

          <div class="form-field">
            <label class="form-label">${escapeHtml(t('wizard.randomize'))}</label>
            <label class="flex items-center gap-2" style="min-height:33px;">
              <input type="checkbox" data-opt-bool="randomize" ${d.randomize ? 'checked' : ''} />
              <span class="text-xs">${escapeHtml(d.randomize ? t('common.yes') : t('common.no'))}</span>
            </label>
          </div>

          <div class="form-field">
            <label class="form-label">${escapeHtml(t('wizard.seed'))}</label>
            <input type="number" min="0" step="1" class="glass-input num" data-opt="seed" value="${escapeHtml(d.seed)}" ${d.randomize ? '' : 'disabled'} />
          </div>
        </div>
      `;
    }

    if (kind === 'BoxBehnken') {
      const validBlocks = BBD_VALID_BLOCKS[k] || [1];
      return `
        <div class="form-grid">
          <div class="form-field">
            <label class="form-label">${escapeHtml(t('wizard.centerPoints'))}</label>
            <input type="number" min="0" max="30" step="1" class="glass-input num" data-opt="center_points" value="${escapeHtml(d.center_points)}" />
          </div>
          <div class="form-field">
            <label class="form-label">${escapeHtml(t('wizard.blocks'))}</label>
            <select class="glass-select" data-opt="blocks">
              ${validBlocks
                .map(
                  (b) =>
                    `<option value="${b}" ${Number(d.blocks) === b ? 'selected' : ''}>${b} ${escapeHtml(
                      b === 1 ? bi('(Unblocked)', '(ไม่แบ่งบล็อก)') : bi('(Orthogonal Blocks)', '(บล็อกตั้งฉาก)')
                    )}</option>`
                )
                .join('')}
            </select>
            <span class="form-hint">${escapeHtml(
              bi(
                'Valid orthogonal blocks depend on k (k=3: 1; k=4: 1 or 3; k=5..7: 1 or 2).',
                'จำนวนบล็อกตั้งฉากขึ้นกับจำนวนปัจจัย k (k=3: 1; k=4: 1 หรือ 3; k=5..7: 1 หรือ 2)'
              )
            )}</span>
          </div>
          <div class="form-field">
            <label class="form-label">${escapeHtml(t('wizard.randomize'))}</label>
            <label class="flex items-center gap-2" style="min-height:33px;">
              <input type="checkbox" data-opt-bool="randomize" ${d.randomize ? 'checked' : ''} />
              <span class="text-xs">${escapeHtml(d.randomize ? t('common.yes') : t('common.no'))}</span>
            </label>
          </div>
          <div class="form-field">
            <label class="form-label">${escapeHtml(t('wizard.seed'))}</label>
            <input type="number" min="0" step="1" class="glass-input num" data-opt="seed" value="${escapeHtml(d.seed)}" ${d.randomize ? '' : 'disabled'} />
          </div>
        </div>
      `;
    }

    if (kind === 'DefinitiveScreening') {
      const m = computeDsdConferenceOrder(k);
      const extra = Math.min(10, Math.max(0, Math.round(Number(d.extra_center_points) || 0)));
      const totalRuns = 2 * m + 1 + extra;
      return `
        <div class="form-grid">
          <div class="form-field">
            <label class="form-label">${escapeHtml(bi('Extra Center Points', 'จุดศูนย์กลางเพิ่มเติม'))}</label>
            <input type="number" min="0" max="10" step="1" class="glass-input num" data-opt="extra_center_points" value="${escapeHtml(d.extra_center_points)}" />
            <span class="form-hint" data-dsd-runs-hint>${escapeHtml(
              bi(
                `Total runs = 2×${m} + 1 + ${extra} = ${totalRuns} (m = ${m} conference matrix)`,
                `จำนวนการทดลองรวม = 2×${m} + 1 + ${extra} = ${totalRuns} แถว (เมทริกซ์ C_${m})`
              )
            )}</span>
          </div>
          <div class="form-field">
            <label class="form-label">${escapeHtml(t('wizard.blocks'))}</label>
            <select class="glass-select" data-opt="blocks">
              <option value="1" ${Number(d.blocks) === 1 ? 'selected' : ''}>1 (${escapeHtml(bi('Unblocked', 'ไม่แบ่งบล็อก'))})</option>
              <option value="2" ${Number(d.blocks) === 2 ? 'selected' : ''}>2 (${escapeHtml(bi('Orthogonal Fold-Over Blocks', 'แบ่ง 2 บล็อกตั้งฉาก'))})</option>
            </select>
            <span class="form-hint">${escapeHtml(
              bi(
                'Main effects remain strictly orthogonal to 2FIs, quadratics, and blocks.',
                'อิทธิพลหลักตั้งฉากกับ 2FI กำลังสอง และบล็อกอย่างสมบูรณ์'
              )
            )}</span>
          </div>
          <div class="form-field">
            <label class="form-label">${escapeHtml(t('wizard.randomize'))}</label>
            <label class="flex items-center gap-2" style="min-height:33px;">
              <input type="checkbox" data-opt-bool="randomize" ${d.randomize ? 'checked' : ''} />
              <span class="text-xs">${escapeHtml(d.randomize ? t('common.yes') : t('common.no'))}</span>
            </label>
          </div>
          <div class="form-field">
            <label class="form-label">${escapeHtml(t('wizard.seed'))}</label>
            <input type="number" min="0" step="1" class="glass-input num" data-opt="seed" value="${escapeHtml(d.seed)}" ${d.randomize ? '' : 'disabled'} />
          </div>
        </div>
      `;
    }

    if (kind === 'DOptimal') {
      const order = ['Linear', '2FI', 'Quadratic'].includes(d.model_order)
        ? d.model_order
        : 'Quadratic';
      const p = computeDOptimalParamCount(d.factors, order);
      const rec = p + 5;
      const n = Math.round(Number(d.num_runs) || 0);
      const hasNumeric = d.factors.some((f) => f.type !== 'Categoric');
      const isTooSmall = n < p;
      return `
        <div class="form-grid">
          <div class="form-field">
            <label class="form-label">${escapeHtml(t('model.orderPreset'))}</label>
            <select class="glass-select" data-opt="model_order">
              <option value="Linear" ${order === 'Linear' ? 'selected' : ''}>${escapeHtml(t('model.order.Linear'))}</option>
              <option value="2FI" ${order === '2FI' ? 'selected' : ''}>${escapeHtml(t('model.order.2FI'))}</option>
              <option value="Quadratic" ${order === 'Quadratic' ? 'selected' : ''}>${escapeHtml(t('model.order.Quadratic'))}</option>
            </select>
            <span class="form-hint" data-dopt-params-hint>${escapeHtml(
              bi(
                `Model parameters p = ${p} (min N = ${p}, recommended = ${rec})`,
                `พารามิเตอร์โมเดล p = ${p} (ขั้นต่ำ N = ${p}, แนะนำ = ${rec})`
              )
            )}</span>
          </div>

          <div class="form-field">
            <label class="form-label">
              ${escapeHtml(bi('Target Runs (N)', 'จำนวนการทดลองเป้าหมาย (N)'))}
              <button
                type="button"
                class="glass-btn glass-btn-ghost glass-btn-sm"
                data-action="dopt-recommended"
                style="margin-left:6px;padding:1px 7px;font-size:11px;min-height:0;"
                title="${escapeHtml(bi('Set to recommended p + 5 runs', 'ตั้งค่าเป็นจำนวนที่แนะนำ p + 5'))}"
              >
                ${escapeHtml(bi(`Rec: ${rec}`, `แนะนำ: ${rec}`))}
              </button>
            </label>
            <input
              type="number"
              min="${p}"
              max="500"
              step="1"
              class="glass-input num"
              data-opt="num_runs"
              value="${escapeHtml(d.num_runs)}"
              style="${isTooSmall ? 'border-color:var(--accent-danger,#dc2626);' : ''}"
            />
            <span
              class="form-hint"
              data-dopt-hint
              style="${isTooSmall ? 'color:var(--accent-danger,#dc2626);font-weight:600;' : ''}"
            >${escapeHtml(
              isTooSmall
                ? bi(
                    `⚠ N (${n}) must be ≥ model parameters p (${p}).`,
                    `⚠ จำนวนแถว N (${n}) ต้องมากกว่าหรือเท่ากับ p (${p})`
                  )
                : bi(
                    `OK: ${n - p} extra degrees of freedom beyond p = ${p}.`,
                    `พร้อมใช้งาน: มีองศาอิสระเพิ่ม ${n - p} จาก p = ${p}`
                  )
            )}</span>
          </div>

          <div class="form-field">
            <label class="form-label">${escapeHtml(t('wizard.centerPoints'))}</label>
            <input
              type="number"
              min="0"
              max="10"
              step="1"
              class="glass-input num"
              data-opt="center_points"
              value="${escapeHtml(hasNumeric ? d.center_points : 0)}"
              ${hasNumeric ? '' : 'disabled'}
            />
            <span class="form-hint">${escapeHtml(
              hasNumeric
                ? bi('Forced center runs (0–10) included inside N.', 'จุดศูนย์กลางบังคับ (0–10) รวมอยู่ใน N')
                : bi('Requires at least one numeric factor.', 'ต้องมีปัจจัยตัวเลขอย่างน้อย 1 ปัจจัย')
            )}</span>
          </div>

          <div class="form-field">
            <label class="form-label">${escapeHtml(bi('Multi-Start Exchanges', 'จำนวนรอบสุ่ม Exchange'))}</label>
            <input type="number" min="4" max="40" step="1" class="glass-input num" data-opt="num_starts" value="${escapeHtml(d.num_starts)}" />
            <span class="form-hint">${escapeHtml(
              bi('4–40 random restarts (default 16) for higher D-efficiency.', '4–40 รอบเริ่มต้น (ค่าเริ่มต้น 16) เพื่อเพิ่ม D-efficiency')
            )}</span>
          </div>

          <div class="form-field">
            <label class="form-label">${escapeHtml(t('wizard.randomize'))}</label>
            <label class="flex items-center gap-2" style="min-height:33px;">
              <input type="checkbox" data-opt-bool="randomize" ${d.randomize ? 'checked' : ''} />
              <span class="text-xs">${escapeHtml(d.randomize ? t('common.yes') : t('common.no'))}</span>
            </label>
          </div>

          <div class="form-field">
            <label class="form-label">${escapeHtml(t('wizard.seed'))}</label>
            <input type="number" min="0" step="1" class="glass-input num" data-opt="seed" value="${escapeHtml(d.seed)}" ${d.randomize ? '' : 'disabled'} />
          </div>
        </div>
      `;
    }

    if (kind === 'TwoLevelFactorial') {
      return `
        <div class="form-grid">
          <div class="form-field">
            <label class="form-label">${escapeHtml(t('wizard.centerPointsPerBlock'))}</label>
            <input type="number" min="0" max="30" step="1" class="glass-input num" data-opt="center_points_per_block" value="${escapeHtml(d.center_points_per_block)}" />
          </div>
          <div class="form-field">
            <label class="form-label">${escapeHtml(t('wizard.replicates'))}</label>
            <input type="number" min="1" max="20" step="1" class="glass-input num" data-opt="replicates" value="${escapeHtml(d.replicates)}" />
          </div>
          <div class="form-field">
            <label class="form-label">${escapeHtml(t('wizard.blocks'))}</label>
            <input type="number" min="1" max="16" step="1" class="glass-input num" data-opt="num_blocks" value="${escapeHtml(d.num_blocks)}" />
            <span class="form-hint">${escapeHtml(
              bi('Power of 2 or divisor of replicates.', 'จำนวนบล็อกเป็นเลขยกกำลังของ 2 หรือจำนวนซ้ำ')
            )}</span>
          </div>
          <div class="form-field">
            <label class="form-label">${escapeHtml(t('wizard.randomize'))}</label>
            <label class="flex items-center gap-2" style="min-height:33px;">
              <input type="checkbox" data-opt-bool="randomize" ${d.randomize ? 'checked' : ''} />
              <span class="text-xs">${escapeHtml(d.randomize ? t('common.yes') : t('common.no'))}</span>
            </label>
          </div>
          <div class="form-field">
            <label class="form-label">${escapeHtml(t('wizard.seed'))}</label>
            <input type="number" min="0" step="1" class="glass-input num" data-opt="seed" value="${escapeHtml(d.seed)}" ${d.randomize ? '' : 'disabled'} />
          </div>
        </div>
      `;
    }

    if (kind === 'FractionalFactorial') {
      const catalog = FRACTIONAL_CATALOG[k] || [];
      const curP = catalog.some((e) => e.p === Number(d.fraction_p))
        ? Number(d.fraction_p)
        : catalog[0]?.p || 1;
      d.fraction_p = curP;

      return `
        <div class="form-grid">
          <div class="form-field" style="grid-column:span 2;">
            <label class="form-label">${escapeHtml(t('wizard.fractionP'))}</label>
            <select class="glass-select" data-opt="fraction_p">
              ${catalog
                .map(
                  (e) =>
                    `<option value="${e.p}" ${curP === e.p ? 'selected' : ''}>p = ${e.p} · 2^(${k}-${e.p}) = ${e.runs} runs · Resolution ${e.res} [${e.gen}]</option>`
                )
                .join('')}
            </select>
          </div>

          <div class="form-field" style="grid-column:span 2;">
            <label class="form-label">${escapeHtml(t('wizard.customGenerators'))}</label>
            <input
              type="text"
              class="glass-input mono"
              data-opt-str="custom_generators_str"
              value="${escapeHtml(d.custom_generators_str || '')}"
              placeholder="e.g. D=ABC  or  E=ABC, F=BCD"
            />
            <span class="form-hint">${escapeHtml(
              bi(
                'Leave blank to use Design-Expert minimum-aberration standard generators.',
                'เว้นว่างเพื่อใช้มาตรฐาน Minimum-Aberration Generators อัตโนมัติ'
              )
            )}</span>
          </div>

          <div class="form-field">
            <label class="form-label">${escapeHtml(t('wizard.centerPoints'))}</label>
            <input type="number" min="0" max="30" step="1" class="glass-input num" data-opt="center_points" value="${escapeHtml(d.center_points)}" />
          </div>
          <div class="form-field">
            <label class="form-label">${escapeHtml(t('wizard.replicates'))}</label>
            <input type="number" min="1" max="10" step="1" class="glass-input num" data-opt="replicates" value="${escapeHtml(d.replicates)}" />
          </div>
          <div class="form-field">
            <label class="form-label">${escapeHtml(t('wizard.randomize'))}</label>
            <label class="flex items-center gap-2" style="min-height:33px;">
              <input type="checkbox" data-opt-bool="randomize" ${d.randomize ? 'checked' : ''} />
              <span class="text-xs">${escapeHtml(d.randomize ? t('common.yes') : t('common.no'))}</span>
            </label>
          </div>
          <div class="form-field">
            <label class="form-label">${escapeHtml(t('wizard.seed'))}</label>
            <input type="number" min="0" step="1" class="glass-input num" data-opt="seed" value="${escapeHtml(d.seed)}" ${d.randomize ? '' : 'disabled'} />
          </div>
        </div>
      `;
    }

    if (kind === 'PlackettBurman') {
      // Auto-bump num_runs if current factor count >= num_runs
      if (k >= Number(d.num_runs)) {
        const nextValid = PB_SIZES.find((n) => k < n) || 24;
        d.num_runs = nextValid;
      }
      return `
        <div class="form-grid">
          <div class="form-field">
            <label class="form-label">${escapeHtml(t('wizard.numRuns'))}</label>
            <select class="glass-select" data-opt="num_runs">
              ${PB_SIZES.map(
                (n) =>
                  `<option value="${n}" ${Number(d.num_runs) === n ? 'selected' : ''} ${k >= n ? 'disabled' : ''}>${n} ${escapeHtml(bi(`runs (up to ${n - 1} factors)`, `แถว (สูงสุด ${n - 1} ปัจจัย)`))}</option>`
              ).join('')}
            </select>
          </div>
          <div class="form-field">
            <label class="form-label">${escapeHtml(t('wizard.centerPoints'))}</label>
            <input type="number" min="0" max="20" step="1" class="glass-input num" data-opt="center_points" value="${escapeHtml(d.center_points)}" />
          </div>
          <div class="form-field">
            <label class="form-label">${escapeHtml(t('wizard.replicates'))}</label>
            <input type="number" min="1" max="10" step="1" class="glass-input num" data-opt="replicates" value="${escapeHtml(d.replicates)}" />
          </div>
          <div class="form-field">
            <label class="form-label">${escapeHtml(t('wizard.randomize'))}</label>
            <label class="flex items-center gap-2" style="min-height:33px;">
              <input type="checkbox" data-opt-bool="randomize" ${d.randomize ? 'checked' : ''} />
              <span class="text-xs">${escapeHtml(d.randomize ? t('common.yes') : t('common.no'))}</span>
            </label>
          </div>
          <div class="form-field">
            <label class="form-label">${escapeHtml(t('wizard.seed'))}</label>
            <input type="number" min="0" step="1" class="glass-input num" data-opt="seed" value="${escapeHtml(d.seed)}" ${d.randomize ? '' : 'disabled'} />
          </div>
        </div>
      `;
    }

    if (kind === 'GeneralFactorial') {
      return `
        <div class="form-grid">
          <div class="form-field">
            <label class="form-label">${escapeHtml(t('wizard.replicates'))}</label>
            <input type="number" min="1" max="30" step="1" class="glass-input num" data-opt="replicates" value="${escapeHtml(d.replicates)}" />
          </div>
          <div class="form-field">
            <label class="form-label">${escapeHtml(t('wizard.blocks'))}</label>
            <input type="number" min="1" max="20" step="1" class="glass-input num" data-opt="num_blocks" value="${escapeHtml(d.num_blocks)}" />
          </div>
          <div class="form-field">
            <label class="form-label">${escapeHtml(t('wizard.randomize'))}</label>
            <label class="flex items-center gap-2" style="min-height:33px;">
              <input type="checkbox" data-opt-bool="randomize" ${d.randomize ? 'checked' : ''} />
              <span class="text-xs">${escapeHtml(d.randomize ? t('common.yes') : t('common.no'))}</span>
            </label>
          </div>
          <div class="form-field">
            <label class="form-label">${escapeHtml(t('wizard.seed'))}</label>
            <input type="number" min="0" step="1" class="glass-input num" data-opt="seed" value="${escapeHtml(d.seed)}" ${d.randomize ? '' : 'disabled'} />
          </div>
        </div>
      `;
    }

    // HistoricalData options
    return `
      <div class="form-grid">
        <div class="form-field">
          <label class="form-label">${escapeHtml(bi('Initial Blank Rows', 'จำนวนแถวเริ่มต้น'))}</label>
          <input type="number" min="1" max="500" step="1" class="glass-input num" data-opt="initial_rows" value="${escapeHtml(d.initial_rows)}" />
        </div>
        <div class="form-field" style="grid-column:span 2;">
          <label class="form-label">${escapeHtml(t('nav.notes'))}</label>
          <input type="text" class="glass-input" data-opt-str="notes" value="${escapeHtml(d.notes || '')}" placeholder="${escapeHtml(t('notes.placeholder'))}" />
        </div>
      </div>
    `;
  }

  function renderFactorsTableHtml(kind, family, d) {
    const isMulti = Boolean(family.multiLevel);
    const canCat = Boolean(family.allowCategoric);
    const canAdd = d.factors.length < family.maxFactors;
    const canRemove = d.factors.length > family.minFactors;

    return `
      <div class="scientific-surface">
        <div class="scientific-surface-header">
          <h3 class="scientific-surface-title">
            <span>🎛️</span>
            <span>${escapeHtml(t('wizard.factors'))}</span>
            <span class="glass-badge badge-primary">${d.factors.length}</span>
          </h3>
          <button type="button" class="glass-btn glass-btn-sm glass-btn-success" data-action="add-factor" ${canAdd ? '' : 'disabled'}>
            ${escapeHtml(t('wizard.addFactor'))}
          </button>
        </div>
        <div class="stat-table-wrap">
          <table class="stat-table">
            <thead>
              <tr>
                <th style="width:58px;">${escapeHtml(t('wizard.id'))}</th>
                <th>${escapeHtml(t('wizard.name'))}</th>
                <th style="width:110px;">${escapeHtml(t('wizard.units'))}</th>
                ${canCat ? `<th style="width:130px;">${escapeHtml(t('wizard.type'))}</th>` : ''}
                ${
                  isMulti
                    ? `<th>${escapeHtml(t('wizard.levels'))}</th>`
                    : `
                      <th style="width:150px;">${escapeHtml(t('wizard.low'))}</th>
                      <th style="width:150px;">${escapeHtml(t('wizard.high'))}</th>
                    `
                }
                <th style="width:52px;text-align:center;"></th>
              </tr>
            </thead>
            <tbody>
              ${d.factors
                .map((f, idx) => {
                  const sym = factorSymbol(idx);
                  const isCat = canCat && f.type === 'Categoric';

                  let levelCells;
                  if (isMulti) {
                    const placeholder =
                      f.type === 'Numeric' ? '100, 150, 200' : 'Level 1, Level 2, Level 3';
                    levelCells = `
                      <td>
                        <input
                          type="text"
                          class="glass-input sm"
                          data-f-idx="${idx}"
                          data-f-key="levelsStr"
                          value="${escapeHtml(f.levelsStr)}"
                          placeholder="${escapeHtml(placeholder)}"
                        />
                      </td>
                    `;
                  } else if (isCat) {
                    levelCells = `
                      <td colspan="2">
                        <input
                          type="text"
                          class="glass-input sm"
                          data-f-idx="${idx}"
                          data-f-key="levelsStr"
                          value="${escapeHtml(f.levelsStr)}"
                          placeholder="${escapeHtml(
                            family.twoLevelCatOnly ? 'Level 1, Level 2' : 'A, B, C'
                          )}"
                        />
                      </td>
                    `;
                  } else {
                    levelCells = `
                      <td>
                        <input
                          type="number"
                          step="any"
                          class="glass-input sm num"
                          data-f-idx="${idx}"
                          data-f-key="low"
                          value="${escapeHtml(f.low)}"
                        />
                      </td>
                      <td>
                        <input
                          type="number"
                          step="any"
                          class="glass-input sm num"
                          data-f-idx="${idx}"
                          data-f-key="high"
                          value="${escapeHtml(f.high)}"
                        />
                      </td>
                    `;
                  }

                  return `
                    <tr>
                      <td><span class="factor-control-code">${escapeHtml(sym)}</span></td>
                      <td>
                        <input
                          type="text"
                          class="glass-input sm"
                          data-f-idx="${idx}"
                          data-f-key="name"
                          value="${escapeHtml(f.name)}"
                        />
                      </td>
                      <td>
                        <input
                          type="text"
                          class="glass-input sm"
                          data-f-idx="${idx}"
                          data-f-key="units"
                          value="${escapeHtml(f.units)}"
                          placeholder="—"
                        />
                      </td>
                      ${
                        canCat
                          ? `
                            <td>
                              <select class="glass-select sm" data-f-idx="${idx}" data-f-key="type">
                                <option value="Numeric" ${f.type !== 'Categoric' ? 'selected' : ''}>${escapeHtml(t('wizard.numeric'))}</option>
                                <option value="Categoric" ${f.type === 'Categoric' ? 'selected' : ''}>${escapeHtml(t('wizard.categoric'))}</option>
                              </select>
                            </td>
                          `
                          : ''
                      }
                      ${levelCells}
                      <td class="text-center">
                        <button
                          type="button"
                          class="glass-btn glass-btn-ghost glass-btn-sm glass-btn-icon"
                          data-remove-factor="${idx}"
                          ${canRemove ? '' : 'disabled'}
                          title="${escapeHtml(t('wizard.remove'))}"
                        >✕</button>
                      </td>
                    </tr>
                  `;
                })
                .join('')}
            </tbody>
          </table>
        </div>
      </div>
    `;
  }

  function renderResponsesTableHtml(d) {
    return `
      <div class="scientific-surface">
        <div class="scientific-surface-header">
          <h3 class="scientific-surface-title">
            <span>📈</span>
            <span>${escapeHtml(t('wizard.responses'))}</span>
            <span class="glass-badge badge-good">${d.responses.length}</span>
          </h3>
          <button type="button" class="glass-btn glass-btn-sm glass-btn-success" data-action="add-response">
            ${escapeHtml(t('wizard.addResponse'))}
          </button>
        </div>
        <div class="stat-table-wrap">
          <table class="stat-table">
            <thead>
              <tr>
                <th style="width:66px;">${escapeHtml(t('wizard.id'))}</th>
                <th>${escapeHtml(t('wizard.name'))}</th>
                <th style="width:140px;">${escapeHtml(t('wizard.units'))}</th>
                <th style="width:52px;text-align:center;"></th>
              </tr>
            </thead>
            <tbody>
              ${d.responses
                .map(
                  (r, idx) => `
                    <tr>
                      <td><span class="glass-badge badge-good mono">R${idx + 1}</span></td>
                      <td>
                        <input
                          type="text"
                          class="glass-input sm"
                          data-r-idx="${idx}"
                          data-r-key="name"
                          value="${escapeHtml(r.name)}"
                        />
                      </td>
                      <td>
                        <input
                          type="text"
                          class="glass-input sm"
                          data-r-idx="${idx}"
                          data-r-key="units"
                          value="${escapeHtml(r.units)}"
                          placeholder="—"
                        />
                      </td>
                      <td class="text-center">
                        <button
                          type="button"
                          class="glass-btn glass-btn-ghost glass-btn-sm glass-btn-icon"
                          data-remove-response="${idx}"
                          ${d.responses.length <= 1 ? 'disabled' : ''}
                          title="${escapeHtml(t('wizard.remove'))}"
                        >✕</button>
                      </td>
                    </tr>
                  `
                )
                .join('')}
            </tbody>
          </table>
        </div>
      </div>
    `;
  }

  function normalizeDraftForKind(kind, d) {
    const k = d.factors.length;
    if (kind === 'CentralComposite' && k < 5) {
      d.half_fraction = false;
    } else if (kind === 'BoxBehnken') {
      const validBlocks = BBD_VALID_BLOCKS[k] || [1];
      if (!validBlocks.includes(Number(d.blocks))) {
        d.blocks = 1;
      }
    } else if (kind === 'DefinitiveScreening') {
      if (Number(d.blocks) !== 1 && Number(d.blocks) !== 2) {
        d.blocks = 1;
      }
    } else if (kind === 'DOptimal') {
      const order = ['Linear', '2FI', 'Quadratic'].includes(d.model_order)
        ? d.model_order
        : 'Quadratic';
      d.model_order = order;
      const p = computeDOptimalParamCount(d.factors, order);
      if (!d._num_runs_manual) {
        d.num_runs = p + 5;
      }
      if (!d.factors.some((f) => f.type !== 'Categoric')) {
        d.center_points = 0;
      }
    } else if (kind === 'FractionalFactorial') {
      const catalog = FRACTIONAL_CATALOG[k] || [];
      if (catalog.length && !catalog.some((e) => e.p === Number(d.fraction_p))) {
        d.fraction_p = catalog[0].p;
      }
    } else if (kind === 'PlackettBurman') {
      if (k >= Number(d.num_runs)) {
        d.num_runs = PB_SIZES.find((n) => k < n) || 24;
      }
    }
  }

  function render() {
    const family = DESIGN_FAMILIES.find((f) => f.kind === activeKind) || DESIGN_FAMILIES[0];
    const d = drafts[activeKind];
    normalizeDraftForKind(activeKind, d);
    const preview = computePreviewStats(activeKind, d);

    container.innerHTML = `
      <div class="stage-content">
        <!-- Page Header -->
        <div class="view-header">
          <div>
            <h1 class="view-title">${escapeHtml(t('wizard.title'))}</h1>
            <p class="view-subtitle">${escapeHtml(t('wizard.subtitle'))}</p>
          </div>
          <div class="view-actions">
            <button type="button" class="glass-btn" data-action="open-import">
              <span>📥</span>
              <span>${escapeHtml(t('ribbon.import'))} (.doex / .csv / .xlsx / .dxpx)</span>
            </button>
            ${
              ctx.state?.design
                ? `
                  <button type="button" class="glass-btn" data-action="back-sheet">
                    <span>←</span>
                    <span>${escapeHtml(t('nav.sheet'))}</span>
                  </button>
                `
                : ''
            }
          </div>
        </div>

        <!-- 1. Built-in Textbook & Benchmark Samples Gallery -->
        <section class="glass-panel p-4 flex-col gap-3">
          <div class="flex items-center justify-between gap-2 flex-wrap">
            <div class="flex items-center gap-2">
              <h2 style="margin:0;font-size:var(--text-base);font-weight:700;">
                🏆 ${escapeHtml(t('wizard.samplesTitle'))}
              </h2>
              <span class="glass-badge badge-primary">
                ${cachedSamples ? `${cachedSamples.length} ${escapeHtml(bi('benchmarks', 'ชุดมาตรฐาน'))}` : '...'}
              </span>
            </div>
            <span class="text-xs text-muted">
              ${escapeHtml(
                bi(
                  'Click any benchmark card to load immediately into the Design Sheet or jump straight to ANOVA.',
                  'คลิกการ์ดตัวอย่างเพื่อโหลดเข้าตารางการทดลองทันที หรือคลิก "วิเคราะห์" เพื่อเปิดหน้า ANOVA'
                )
              )}
            </span>
          </div>
          ${renderSampleGalleryHtml()}
        </section>

        <!-- 2. Design Builder Workspace -->
        <section class="glass-panel p-4 flex-col gap-4">
          <div class="flex items-center justify-between gap-2 flex-wrap">
            <h2 style="margin:0;font-size:var(--text-base);font-weight:700;">
              ⚗️ ${escapeHtml(t('wizard.selectType'))}
            </h2>
            <span class="glass-pill">
              <strong class="mono" style="color:var(--accent-primary);" data-preview-runs>${preview.runs} ${escapeHtml(bi('runs', 'การทดลอง'))}</strong>
              <span class="text-muted" data-preview-detail>· ${escapeHtml(preview.detail)}</span>
            </span>
          </div>

          <!-- 7 Design Family Selector Tabs/Cards -->
          <div class="design-type-grid">
            ${DESIGN_FAMILIES.map(
              (fam) => `
                <button
                  type="button"
                  class="glass-card interactive design-type-card ${fam.kind === activeKind ? 'selected' : ''}"
                  data-select-kind="${fam.kind}"
                >
                  <div class="flex items-center justify-between gap-2 w-full">
                    <span style="font-weight:700;font-size:var(--text-sm);color:var(--text-primary);">
                      ${escapeHtml(t(fam.titleKey))}
                    </span>
                    <span class="glass-badge ${fam.badgeClass}">${escapeHtml(fam.badge)}</span>
                  </div>
                  <span class="text-xs text-muted" style="line-height:1.4;">
                    ${escapeHtml(t(fam.descKey))}
                  </span>
                </button>
              `
            ).join('')}
          </div>

          ${
            activeKind === 'HistoricalData'
              ? `
                <!-- Direct File Import Dropzone inside Historical Data tab -->
                <div
                  class="glass-card interactive p-4 text-center"
                  data-wizard-dropzone="true"
                  style="border-style:dashed;border-width:1.5px;cursor:pointer;"
                >
                  <input
                    type="file"
                    accept=".doex,.dxpx,.xlsx,.csv,.tsv,.txt,.json,.xml"
                    style="display:none;"
                    data-wizard-file-input="true"
                  />
                  <div style="font-size:1.5rem;margin-bottom:4px;">📥</div>
                  <div style="font-weight:700;color:var(--text-primary);">
                    ${escapeHtml(
                      bi(
                        'Drop CSV, TSV, Excel (.xlsx), Design-Expert (.dxpx), or Project (.doex) here',
                        'ลากไฟล์ CSV, TSV, Excel (.xlsx), Design-Expert (.dxpx) หรือ .doex มาวางที่นี่'
                      )
                    )}
                  </div>
                  <div class="text-xs text-muted mt-2">
                    ${escapeHtml(
                      bi(
                        'Or click to pick a file & preview columns, or build a blank custom table below.',
                        'หรือคลิกเพื่อเลือกไฟล์พร้อมดูตัวอย่างคอลัมน์ หรือสร้างตารางว่างกำหนดเองด้านล่าง'
                      )
                    )}
                  </div>
                </div>
              `
              : ''
          }

          ${
            builderError
              ? `
                <div class="alert-critical">
                  <span class="alert-icon">⚠️</span>
                  <div class="alert-content">${escapeHtml(builderError)}</div>
                </div>
              `
              : ''
          }

          <!-- Study Name Input -->
          <div class="form-grid">
            <div class="form-field" style="grid-column:span 2;">
              <label class="form-label">${escapeHtml(t('wizard.designName'))}</label>
              <input
                type="text"
                class="glass-input"
                data-draft-name="true"
                value="${escapeHtml(d.name)}"
                placeholder="${escapeHtml(t(family.titleKey))}"
              />
            </div>
          </div>

          <!-- Factors Editor -->
          ${renderFactorsTableHtml(activeKind, family, d)}

          <!-- Design-Specific Options -->
          <div class="glass-card p-3 flex-col gap-3">
            <div class="form-label" style="font-size:var(--text-sm);color:var(--text-primary);">
              ⚙️ ${escapeHtml(t('wizard.options'))}
            </div>
            ${renderOptionsHtml(activeKind, d)}
          </div>

          <!-- Responses Editor -->
          ${renderResponsesTableHtml(d)}

          <!-- Build Action Footer -->
          <div class="flex items-center justify-between gap-3 flex-wrap" style="padding-top:6px;">
            <div class="flex items-center gap-2 flex-wrap text-xs text-muted">
              <span class="glass-badge badge-primary">${escapeHtml(t(family.titleKey))}</span>
              <span data-footer-preview>${preview.runs} ${escapeHtml(bi('runs', 'การทดลอง'))} · ${d.factors.length} ${escapeHtml(bi('factors', 'ปัจจัย'))} · ${d.responses.length} ${escapeHtml(bi('response(s)', 'ผลตอบสนอง'))}</span>
            </div>
            <button type="button" class="glass-btn-primary glass-btn-lg" data-action="build-design" ${building ? 'disabled' : ''}>
              ${building ? '<span class="loading-spinner"></span>' : '<span>✨</span>'}
              <span>${escapeHtml(building ? t('common.loading') : t('wizard.buildDesign'))}</span>
            </button>
          </div>
        </section>
      </div>
    `;

    wireEvents(family, d);
  }

  function updateLivePreviewBadges() {
    const d = drafts[activeKind];
    if (activeKind === 'DOptimal' && !d._num_runs_manual) {
      const pAuto = computeDOptimalParamCount(d.factors, d.model_order || 'Quadratic');
      d.num_runs = pAuto + 5;
      const runsInput = container.querySelector('[data-opt="num_runs"]');
      if (runsInput && document.activeElement !== runsInput) {
        runsInput.value = String(d.num_runs);
      }
    }
    const preview = computePreviewStats(activeKind, d);
    const runsEl = container.querySelector('[data-preview-runs]');
    const detailEl = container.querySelector('[data-preview-detail]');
    const footerEl = container.querySelector('[data-footer-preview]');
    if (runsEl) runsEl.textContent = `${preview.runs} ${bi('runs', 'การทดลอง')}`;
    if (detailEl) detailEl.textContent = `· ${preview.detail}`;
    if (footerEl) {
      footerEl.textContent = `${preview.runs} ${bi('runs', 'การทดลอง')} · ${d.factors.length} ${bi('factors', 'ปัจจัย')} · ${d.responses.length} ${bi('response(s)', 'ผลตอบสนอง')}`;
    }

    if (activeKind === 'DefinitiveScreening') {
      const m = computeDsdConferenceOrder(d.factors.length);
      const extra = Math.min(10, Math.max(0, Math.round(Number(d.extra_center_points) || 0)));
      const totalRuns = 2 * m + 1 + extra;
      const dsdHint = container.querySelector('[data-dsd-runs-hint]');
      if (dsdHint) {
        dsdHint.textContent = bi(
          `Total runs = 2×${m} + 1 + ${extra} = ${totalRuns} (m = ${m} conference matrix)`,
          `จำนวนการทดลองรวม = 2×${m} + 1 + ${extra} = ${totalRuns} แถว (เมทริกซ์ C_${m})`
        );
      }
    } else if (activeKind === 'DOptimal') {
      const order = d.model_order || 'Quadratic';
      const p = computeDOptimalParamCount(d.factors, order);
      const rec = p + 5;
      const n = Math.round(Number(d.num_runs) || 0);
      const isTooSmall = n < p;
      const paramsHint = container.querySelector('[data-dopt-params-hint]');
      const runsHint = container.querySelector('[data-dopt-hint]');
      const runsInput = container.querySelector('[data-opt="num_runs"]');
      const recBtn = container.querySelector('[data-action="dopt-recommended"]');
      if (paramsHint) {
        paramsHint.textContent = bi(
          `Model parameters p = ${p} (min N = ${p}, recommended = ${rec})`,
          `พารามิเตอร์โมเดล p = ${p} (ขั้นต่ำ N = ${p}, แนะนำ = ${rec})`
        );
      }
      if (recBtn) {
        recBtn.textContent = bi(`Rec: ${rec}`, `แนะนำ: ${rec}`);
      }
      if (runsInput) {
        runsInput.min = String(p);
        runsInput.style.borderColor = isTooSmall ? 'var(--accent-danger,#dc2626)' : '';
      }
      if (runsHint) {
        runsHint.style.color = isTooSmall ? 'var(--accent-danger,#dc2626)' : '';
        runsHint.style.fontWeight = isTooSmall ? '600' : '';
        runsHint.textContent = isTooSmall
          ? bi(
              `⚠ N (${n}) must be ≥ model parameters p (${p}).`,
              `⚠ จำนวนแถว N (${n}) ต้องมากกว่าหรือเท่ากับ p (${p})`
            )
          : bi(
              `OK: ${n - p} extra degrees of freedom beyond p = ${p}.`,
              `พร้อมใช้งาน: มีองศาอิสระเพิ่ม ${n - p} จาก p = ${p}`
            );
      }
    }
  }

  function wireEvents(family, d) {
    // Header actions
    container.querySelector('[data-action="open-import"]')?.addEventListener('click', () => {
      openImportModal(ctx);
    });
    container.querySelector('[data-action="back-sheet"]')?.addEventListener('click', () => {
      ctx.navigate?.('sheet');
    });
    container.querySelector('[data-action="retry-samples"]')?.addEventListener('click', () => {
      cachedSamples = null;
      samplesLoadError = '';
      render();
      ensureSamplesLoaded();
    });

    // Sample benchmark cards
    container.querySelectorAll('[data-sample-card]').forEach((card) => {
      const sid = card.getAttribute('data-sample-card');
      card.addEventListener('click', () => handleLoadSample(sid, 'sheet'));
      card.addEventListener('keydown', (e) => {
        if (e.key === 'Enter' || e.key === ' ') {
          e.preventDefault();
          handleLoadSample(sid, 'sheet');
        }
      });
    });
    container.querySelectorAll('[data-sample-load]').forEach((btn) => {
      btn.addEventListener('click', (e) => {
        e.stopPropagation();
        handleLoadSample(btn.getAttribute('data-sample-load'), 'sheet');
      });
    });
    container.querySelectorAll('[data-sample-analyze]').forEach((btn) => {
      btn.addEventListener('click', (e) => {
        e.stopPropagation();
        handleLoadSample(btn.getAttribute('data-sample-analyze'), 'analysis');
      });
    });

    // Design Family tabs
    container.querySelectorAll('[data-select-kind]').forEach((btn) => {
      btn.addEventListener('click', () => {
        const nextKind = btn.getAttribute('data-select-kind');
        if (nextKind && nextKind !== activeKind) {
          activeKind = nextKind;
          builderError = '';
          render();
        }
      });
    });

    // HistoricalData direct import dropzone
    const wizDrop = container.querySelector('[data-wizard-dropzone="true"]');
    const wizFileInput = container.querySelector('[data-wizard-file-input="true"]');
    wizDrop?.addEventListener('click', () => wizFileInput?.click());
    wizFileInput?.addEventListener('change', (e) => {
      const f = e.target.files?.[0];
      if (f) openImportModal(ctx, { initialFile: f });
    });
    wizDrop?.addEventListener('dragover', (e) => {
      e.preventDefault();
      wizDrop.style.borderColor = 'var(--accent-primary)';
    });
    wizDrop?.addEventListener('dragleave', () => {
      wizDrop.style.borderColor = '';
    });
    wizDrop?.addEventListener('drop', (e) => {
      e.preventDefault();
      wizDrop.style.borderColor = '';
      const f = e.dataTransfer?.files?.[0];
      if (f) openImportModal(ctx, { initialFile: f });
    });

    // Design Name
    container.querySelector('[data-draft-name="true"]')?.addEventListener('input', (e) => {
      d.name = e.target.value;
    });

    // Factor edits
    container.querySelectorAll('[data-f-idx]').forEach((el) => {
      const idx = Number(el.getAttribute('data-f-idx'));
      const key = el.getAttribute('data-f-key');
      const evtName = el.tagName === 'SELECT' ? 'change' : 'input';
      el.addEventListener(evtName, (e) => {
        if (!d.factors[idx]) return;
        if (key === 'low' || key === 'high') {
          d.factors[idx][key] = e.target.value;
        } else if (key === 'type') {
          d.factors[idx].type = e.target.value;
          if (e.target.value === 'Categoric' && !d.factors[idx].levelsStr) {
            d.factors[idx].levelsStr = family.multiLevel ? 'L1, L2, L3' : 'Low, High';
          }
          if (e.target.value === 'Numeric' && family.multiLevel && !d.factors[idx].levelsStr) {
            d.factors[idx].levelsStr = '10, 20, 30';
          }
          render();
          return;
        } else {
          d.factors[idx][key] = e.target.value;
          if (key === 'levelsStr') updateLivePreviewBadges();
        }
      });
    });

    // Add / Remove Factor
    container.querySelector('[data-action="add-factor"]')?.addEventListener('click', () => {
      if (d.factors.length >= family.maxFactors) return;
      const nextSym = factorSymbol(d.factors.length);
      d.factors.push({
        name: `Factor ${nextSym}`,
        units: '',
        type: 'Numeric',
        low: 0,
        high: 100,
        levelsStr: family.multiLevel ? '10, 20, 30' : 'Low, High',
      });
      render();
    });

    container.querySelectorAll('[data-remove-factor]').forEach((btn) => {
      btn.addEventListener('click', () => {
        if (d.factors.length <= family.minFactors) return;
        const idx = Number(btn.getAttribute('data-remove-factor'));
        d.factors.splice(idx, 1);
        render();
      });
    });

    // D-Optimal recommended runs button
    container.querySelector('[data-action="dopt-recommended"]')?.addEventListener('click', () => {
      if (activeKind !== 'DOptimal') return;
      const p = computeDOptimalParamCount(d.factors, d.model_order || 'Quadratic');
      d._num_runs_manual = false;
      d.num_runs = p + 5;
      render();
    });

    // Options edits
    container.querySelectorAll('[data-opt]').forEach((el) => {
      const key = el.getAttribute('data-opt');
      const evtName = el.tagName === 'SELECT' ? 'change' : 'input';
      el.addEventListener(evtName, (e) => {
        d[key] = el.type === 'number' ? Number(e.target.value) : e.target.value;
        if (activeKind === 'DOptimal' && key === 'num_runs') {
          d._num_runs_manual = true;
          updateLivePreviewBadges();
          return;
        }
        if (
          key === 'alpha_mode' ||
          key === 'blocks' ||
          key === 'fraction_p' ||
          key === 'model_order' ||
          (key === 'num_runs' && activeKind === 'PlackettBurman')
        ) {
          render();
        } else {
          updateLivePreviewBadges();
        }
      });
    });

    container.querySelectorAll('[data-opt-str]').forEach((el) => {
      const key = el.getAttribute('data-opt-str');
      el.addEventListener('input', (e) => {
        d[key] = e.target.value;
        updateLivePreviewBadges();
      });
    });

    container.querySelectorAll('[data-opt-bool]').forEach((el) => {
      const key = el.getAttribute('data-opt-bool');
      el.addEventListener('change', (e) => {
        d[key] = e.target.checked;
        render();
      });
    });

    // Response edits
    container.querySelectorAll('[data-r-idx]').forEach((el) => {
      const idx = Number(el.getAttribute('data-r-idx'));
      const key = el.getAttribute('data-r-key');
      el.addEventListener('input', (e) => {
        if (d.responses[idx]) d.responses[idx][key] = e.target.value;
      });
    });

    container.querySelector('[data-action="add-response"]')?.addEventListener('click', () => {
      const n = d.responses.length + 1;
      d.responses.push({ name: `Response ${n}`, units: '' });
      render();
    });

    container.querySelectorAll('[data-remove-response]').forEach((btn) => {
      btn.addEventListener('click', () => {
        if (d.responses.length <= 1) return;
        const idx = Number(btn.getAttribute('data-remove-response'));
        d.responses.splice(idx, 1);
        render();
      });
    });

    // Build Design primary button
    container.querySelector('[data-action="build-design"]')?.addEventListener('click', handleBuildDesign);
  }

  render();
  ensureSamplesLoaded();

  return () => {
    disposed = true;
  };
}

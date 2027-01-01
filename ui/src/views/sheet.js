/**
 * LuminaDOE — Design Summary, Interactive Design Sheet & Study Notes Views
 * Zero dependencies, ES2022.
 *
 * Exports:
 *   - renderSummary(container, ctx)
 *   - renderSheet(container, ctx)
 *   - renderNotes(container, ctx)
 *   - openImportModal(ctx, opts?)
 *   - openAugmentModal(ctx, opts?)
 */

import {
  api,
  copyText,
  downloadBase64,
  downloadText,
  fileToBase64,
  fileToText,
} from '../api.js';
import { formatNum, getLang, t } from '../i18n.js';

const MAX_UNDO_HISTORY = 50;

// Undo / Redo stacks scoped per active design reference identity
// Entries are either:
//   - { kind: 'snapshot', design: <deepClone> } for structural edits
//   - { kind: 'cell', rowIdx, target, fieldIdx, prev, next } for O(1) inline cell edits
let undoStack = [];
let redoStack = [];
let trackedDesignRef = null;

// Track active render generation per container to avoid redundant double renders
// if ctx.updateDesign synchronously triggers a full view re-render.
const containerRenderGen = new WeakMap();

// Track active renderSheet teardown per container so internal rerenders never
// leak document/window/gridTable listeners.
const containerSheetCleanup = new WeakMap();

/* ==========================================================================
   Shared Helpers
   ========================================================================== */

const HTML_ESCAPE_RE = /[&<>"']/;

function bi(en, th) {
  return getLang() === 'th' ? th : en;
}

function escapeHtml(str) {
  const s = String(str ?? '');
  if (!s || !HTML_ESCAPE_RE.test(s)) return s;
  return s
    .replace(/&/g, '&amp;')
    .replace(/</g, '&lt;')
    .replace(/>/g, '&gt;')
    .replace(/"/g, '&quot;')
    .replace(/'/g, '&#39;');
}

function deepClone(obj) {
  if (typeof structuredClone === 'function') {
    try {
      return structuredClone(obj);
    } catch {
      // Fallback to JSON clone below
    }
  }
  return JSON.parse(JSON.stringify(obj));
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

function isNumericFactor(f) {
  return String(f?.type || '').toLowerCase() !== 'categoric';
}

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
    HistoricalData: bi('Historical / Custom Data', 'ข้อมูลที่มีอยู่แล้ว / กำหนดเอง'),
  };
  return map[kind] || kind || '—';
}

function pointTypeBadgeClass(pt) {
  switch (pt) {
    case 'Factorial':
      return 'badge-primary';
    case 'Axial':
      return 'badge-info';
    case 'Center':
      return 'badge-violet';
    case 'Edge':
      return 'badge-good';
    case 'Vertex':
      return 'badge-warn';
    default:
      return 'badge-neutral';
  }
}

function pointTypeRowClass(pt) {
  if (pt === 'Center') return 'row-center';
  if (pt === 'Axial') return 'row-axial';
  return '';
}

function parseNullableNumber(raw) {
  if (raw === null || raw === undefined) return { ok: true, value: null };
  const s = String(raw).trim();
  if (
    s === '' ||
    s === '-' ||
    s === '—' ||
    /^n\/?a$/i.test(s) ||
    /^null$/i.test(s) ||
    /^nan$/i.test(s)
  ) {
    return { ok: true, value: null };
  }
  const cleaned = s.replace(/,/g, '');
  const n = Number(cleaned);
  if (!Number.isFinite(n)) return { ok: false, value: null };
  return { ok: true, value: n };
}

function formatCellNum(v) {
  if (v === null || v === undefined || v === '') return '';
  const n = Number(v);
  if (!Number.isFinite(n)) return '';
  if (Number.isInteger(n) && Math.abs(n) < 1e10) return String(n);
  // Preserve readable precision without trailing noise
  return Number(n.toPrecision(10)).toString();
}

function collectAnalysesList(ctx) {
  const design = ctx?.state?.design;
  const raw = ctx?.state?.analyses;
  const list = [];
  if (Array.isArray(raw)) {
    for (const item of raw) {
      if (item && typeof item === 'object') list.push(item);
    }
  } else if (raw instanceof Map) {
    for (const item of raw.values()) {
      if (item && typeof item === 'object') list.push(item);
    }
  } else if (raw && typeof raw === 'object') {
    const keys = Object.keys(raw).sort((a, b) => Number(a) - Number(b));
    for (const k of keys) {
      if (raw[k] && typeof raw[k] === 'object') list.push(raw[k]);
    }
  }
  if (!list.length && design?.responses?.length && typeof ctx?.getAnalysisConfig === 'function') {
    for (let i = 0; i < design.responses.length; i++) {
      const cfg = ctx.getAnalysisConfig(i);
      if (cfg) list.push(cfg);
    }
  }
  return list;
}

function syncUndoDesignTracking(design) {
  if (!design) {
    undoStack = [];
    redoStack = [];
    trackedDesignRef = null;
    return;
  }
  // Reset stacks only if a brand-new design (different name/structure identity) was loaded
  if (trackedDesignRef && trackedDesignRef !== design) {
    const sameIdentity =
      trackedDesignRef.name === design.name &&
      trackedDesignRef.kind === design.kind &&
      trackedDesignRef.factors?.length === design.factors?.length;
    if (!sameIdentity) {
      undoStack = [];
      redoStack = [];
    }
  }
  trackedDesignRef = design;
}

function pushUndoEntry(entry) {
  if (!entry) return;
  undoStack.push(entry);
  if (undoStack.length > MAX_UNDO_HISTORY) {
    undoStack.shift();
  }
  redoStack = [];
}

function pushUndoSnapshot(design) {
  if (!design) return;
  pushUndoEntry({
    kind: 'snapshot',
    design: deepClone(design),
  });
}

function pushUndoCellDelta(delta) {
  if (!delta) return;
  pushUndoEntry({
    kind: 'cell',
    rowIdx: delta.rowIdx,
    target: delta.target,
    fieldIdx: delta.fieldIdx ?? 0,
    prev: delta.prev,
    next: delta.next,
  });
}

function getDistinctBlockCount(rows) {
  const set = new Set();
  for (const r of rows || []) {
    if (!r.ignored) set.add(r.block || 1);
  }
  if (set.size === 0 && rows?.length) {
    for (const r of rows) set.add(r.block || 1);
  }
  return Math.max(1, set.size);
}

function renderEmptyDesignState(container, ctx) {
  container.innerHTML = `
    <div class="stage-content">
      <div class="glass-panel empty-state">
        <div style="font-size:2rem;opacity:0.75;">⚗️</div>
        <h2 class="empty-state-title">${escapeHtml(t('app.noDesign'))}</h2>
        <p class="text-muted">${escapeHtml(t('wizard.subtitle'))}</p>
        <div class="flex gap-2 mt-2">
          <button type="button" class="glass-btn-primary" data-action="go-wizard">
            ${escapeHtml(t('nav.wizard'))}
          </button>
        </div>
      </div>
    </div>
  `;
  container.querySelector('[data-action="go-wizard"]')?.addEventListener('click', () => {
    ctx.navigate?.('wizard');
  });
}

function safeUpdateAndMaybeRerender(container, ctx, mutator, rerenderFn) {
  const nextGen = (containerRenderGen.get(container) || 0) + 1;
  containerRenderGen.set(container, nextGen);
  ctx.updateDesign?.(mutator);
  trackedDesignRef = ctx.state?.design || null;
  // If ctx.updateDesign did NOT trigger a synchronous re-render of this view, refresh now
  if (containerRenderGen.get(container) === nextGen && container.isConnected && rerenderFn) {
    rerenderFn();
  }
}

/* ==========================================================================
   Shared Export Helper (.doex, .csv, .xlsx, .docx, .html)
   ========================================================================== */

async function performExport(format, ctx) {
  const design = ctx.state?.design;
  if (!design) {
    ctx.toast?.(t('app.noDesign'), 'warn');
    return;
  }
  const analyses = collectAnalysesList(ctx);
  const lang = ctx.state?.lang || getLang();

  try {
    if (format === 'xlsx' || format === 'docx') {
      const res = await api.exportBinaryBase64({
        format,
        table: design,
        analyses,
        lang,
      });
      downloadBase64(res.filename, res.base64, res.mime);
      ctx.toast?.(
        bi(`Exported ${res.filename}`, `ส่งออกไฟล์ ${res.filename} เรียบร้อยแล้ว`),
        'good'
      );
    } else {
      const apiFormat = format === 'html' ? 'html_report' : format;
      const res = await api.exportText({
        format: apiFormat,
        table: design,
        analyses,
        lang,
      });
      downloadText(res.filename, res.content, res.mime);
      ctx.toast?.(
        bi(`Exported ${res.filename}`, `ส่งออกไฟล์ ${res.filename} เรียบร้อยแล้ว`),
        'good'
      );
    }
  } catch (err) {
    ctx.toast?.(err?.message || String(err), 'error');
  }
}

/* ==========================================================================
   Client-Side Delimited Preview Parser (CSV / TSV) for Import Modal
   ========================================================================== */

function detectDelimiter(text) {
  const firstLines = String(text || '')
    .split(/\r?\n/)
    .map((l) => l.trim())
    .filter(Boolean)
    .slice(0, 5);
  const sample = firstLines.join('\n');
  const tabs = (sample.match(/\t/g) || []).length;
  const commas = (sample.match(/,/g) || []).length;
  const semis = (sample.match(/;/g) || []).length;
  if (tabs >= commas && tabs >= semis && tabs > 0) return '\t';
  if (semis > commas && semis > 0) return ';';
  return ',';
}

function parseDelimitedPreview(text, delim) {
  const rows = [];
  let row = [];
  let cell = '';
  let inQuotes = false;
  const s = String(text || '');

  for (let i = 0; i < s.length; i++) {
    const ch = s[i];
    if (inQuotes) {
      if (ch === '"') {
        if (s[i + 1] === '"') {
          cell += '"';
          i += 1;
        } else {
          inQuotes = false;
        }
      } else {
        cell += ch;
      }
    } else if (ch === '"') {
      inQuotes = true;
    } else if (ch === delim) {
      row.push(cell.trim());
      cell = '';
    } else if (ch === '\r') {
      // handled on \n or standalone
      if (s[i + 1] === '\n') i += 1;
      row.push(cell.trim());
      if (row.some((c) => c !== '')) rows.push(row);
      row = [];
      cell = '';
    } else if (ch === '\n') {
      row.push(cell.trim());
      if (row.some((c) => c !== '')) rows.push(row);
      row = [];
      cell = '';
    } else {
      cell += ch;
    }
  }
  if (cell.length > 0 || row.length > 0) {
    row.push(cell.trim());
    if (row.some((c) => c !== '')) rows.push(row);
  }

  if (!rows.length) return { headers: [], previewRows: [] };
  const headers = rows[0];
  const previewRows = rows.slice(1, 13);
  return { headers, previewRows };
}

function looksLikeExportedCsv(headers) {
  if (!headers || headers.length < 5) return false;
  const norm = headers.slice(0, 4).map((h) => String(h || '').trim().toLowerCase());
  return (
    (norm[0] === 'std' || norm[0] === 'std_order' || norm[0] === 'std order') &&
    (norm[1] === 'run' || norm[1] === 'run_order' || norm[1] === 'run order') &&
    norm[2] === 'block'
  );
}

function guessResponseColumnIndices(headers, previewRows) {
  if (!headers || headers.length < 2) return [];
  const metaRegex = /^(std|std_order|run|run_order|block|point\s*type|point_type|ignored|note|notes)$/i;
  const respHintRegex = /^(r\d+|y\d*|yield|response|viscosity|rate|conversion|strength|mw|output|target)/i;

  const hinted = [];
  for (let i = 0; i < headers.length; i++) {
    const h = String(headers[i] || '').trim();
    if (metaRegex.test(h)) continue;
    if (respHintRegex.test(h)) hinted.push(i);
  }
  if (hinted.length > 0 && hinted.length < headers.length) {
    return hinted;
  }

  // Fallback: last non-meta column that looks numeric
  for (let i = headers.length - 1; i >= 1; i--) {
    const h = String(headers[i] || '').trim();
    if (metaRegex.test(h)) continue;
    const vals = previewRows.map((r) => r[i]).filter((v) => v !== undefined && v !== '');
    if (!vals.length || vals.every((v) => Number.isFinite(Number(String(v).replace(/,/g, ''))))) {
      return [i];
    }
  }
  return [headers.length - 1];
}

/* ==========================================================================
   Clean Import Modal (.doex / .dxpx / .xlsx / .csv / .tsv)
   ========================================================================== */

export function openImportModal(ctx, opts = {}) {
  // Remove any existing import modal
  document.querySelectorAll('.luminadoe-import-modal').forEach((el) => el.remove());

  const modalState = {
    mode: 'idle', // 'idle' | 'text' | 'xlsx'
    format: 'csv', // 'csv' | 'tsv' | 'exported_csv' | 'doex' | 'dxpx' | 'xlsx'
    filename: '',
    designName: '',
    textContent: '',
    xlsxBase64: '',
    headers: [],
    previewRows: [],
    responseCols: new Set(),
    useExportedCsv: false,
    exportedNumResponses: 1,
    loading: false,
    error: '',
  };

  const overlay = document.createElement('div');
  overlay.className = 'modal-overlay luminadoe-import-modal';
  overlay.setAttribute('role', 'dialog');
  overlay.setAttribute('aria-modal', 'true');

  function closeModal() {
    window.removeEventListener('keydown', onKeyDown);
    overlay.remove();
  }

  function onKeyDown(e) {
    if (e.key === 'Escape') {
      e.preventDefault();
      closeModal();
    }
  }
  window.addEventListener('keydown', onKeyDown);
  overlay.addEventListener('click', (e) => {
    if (e.target === overlay) closeModal();
  });

  async function loadFile(file) {
    if (!file) return;
    modalState.error = '';
    modalState.filename = file.name || 'imported';
    const stem = modalState.filename.replace(/\.[^.]+$/, '') || 'Imported Design';
    modalState.designName = stem;
    const ext = (modalState.filename.split('.').pop() || '').toLowerCase();

    try {
      modalState.loading = true;
      renderModal();

      if (ext === 'xlsx') {
        const b64 = await fileToBase64(file);
        modalState.mode = 'xlsx';
        modalState.format = 'xlsx';
        modalState.xlsxBase64 = b64;
        modalState.textContent = '';

        // Inspect columns & preview via Rust engine
        const inspected = await api.importXlsxBase64({
          base64: b64,
          name: stem,
          response_cols: null,
        });
        modalState.headers = inspected.headers || [];
        modalState.previewRows = (inspected.preview_rows || []).slice(0, 12);
        const guessed = guessResponseColumnIndices(modalState.headers, modalState.previewRows);
        modalState.responseCols = new Set(guessed);
      } else {
        const text = await fileToText(file);
        modalState.mode = 'text';
        modalState.textContent = text;
        modalState.xlsxBase64 = '';

        if (ext === 'doex' || ext === 'json') {
          modalState.format = 'doex';
          modalState.headers = [];
          modalState.previewRows = [];
          modalState.responseCols = new Set();
        } else if (ext === 'dxpx' || ext === 'xml') {
          modalState.format = 'dxpx';
          modalState.headers = [];
          modalState.previewRows = [];
          modalState.responseCols = new Set();
        } else {
          const isTsv = ext === 'tsv' || detectDelimiter(text) === '\t';
          modalState.format = isTsv ? 'tsv' : 'csv';
          const delim = isTsv ? '\t' : detectDelimiter(text);
          const { headers, previewRows } = parseDelimitedPreview(text, delim);
          modalState.headers = headers;
          modalState.previewRows = previewRows;
          modalState.useExportedCsv = !isTsv && looksLikeExportedCsv(headers);
          const guessed = guessResponseColumnIndices(headers, previewRows);
          modalState.responseCols = new Set(guessed);
          modalState.exportedNumResponses = Math.max(1, guessed.length);
        }
      }
    } catch (err) {
      modalState.error = err?.message || String(err);
    } finally {
      modalState.loading = false;
      renderModal();
    }
  }

  function parsePastedText(text) {
    modalState.error = '';
    modalState.textContent = text;
    const trimmed = String(text || '').trim();
    if (!trimmed) {
      modalState.mode = 'idle';
      modalState.headers = [];
      modalState.previewRows = [];
      modalState.responseCols = new Set();
      renderModal();
      return;
    }

    modalState.mode = 'text';
    if (!modalState.designName) modalState.designName = bi('Imported Data', 'ข้อมูลที่นำเข้า');

    if (trimmed.startsWith('{') && trimmed.includes('"factors"')) {
      modalState.format = 'doex';
      modalState.headers = [];
      modalState.previewRows = [];
    } else if (trimmed.startsWith('<') && /<design/i.test(trimmed)) {
      modalState.format = 'dxpx';
      modalState.headers = [];
      modalState.previewRows = [];
    } else {
      const delim = detectDelimiter(trimmed);
      modalState.format = delim === '\t' ? 'tsv' : 'csv';
      const { headers, previewRows } = parseDelimitedPreview(trimmed, delim);
      modalState.headers = headers;
      modalState.previewRows = previewRows;
      modalState.useExportedCsv = delim !== '\t' && looksLikeExportedCsv(headers);
      const guessed = guessResponseColumnIndices(headers, previewRows);
      modalState.responseCols = new Set(guessed);
      modalState.exportedNumResponses = Math.max(1, guessed.length);
    }
    renderModal();
  }

  async function commitImport() {
    modalState.error = '';
    const name = modalState.designName.trim() || bi('Imported Design', 'แผนการทดลองที่นำเข้า');

    try {
      modalState.loading = true;
      renderModal();

      if (modalState.mode === 'xlsx') {
        const responseCols = Array.from(modalState.responseCols).sort((a, b) => a - b);
        const res = await api.importXlsxBase64({
          base64: modalState.xlsxBase64,
          name,
          response_cols: responseCols.length ? responseCols : null,
        });
        await Promise.resolve(ctx.setDesign?.(res.design, []));
        ctx.toast?.(
          bi(
            `Imported "${res.design.name}" (${res.design.rows.length} runs)`,
            `นำเข้า "${res.design.name}" (${res.design.rows.length} แถว) เรียบร้อยแล้ว`
          ),
          'good'
        );
        closeModal();
        ctx.navigate?.('sheet');
        return;
      }

      if (!modalState.textContent.trim()) {
        modalState.error = bi(
          'Choose a file or paste data to import.',
          'กรุณาเลือกไฟล์หรือวางข้อมูลที่ต้องการนำเข้า'
        );
        modalState.loading = false;
        renderModal();
        return;
      }

      const fmt =
        modalState.format === 'csv' && modalState.useExportedCsv
          ? 'exported_csv'
          : modalState.format;

      const payload = {
        format: fmt,
        content: modalState.textContent,
        name,
      };
      if (fmt === 'csv' || fmt === 'tsv') {
        const cols = Array.from(modalState.responseCols).sort((a, b) => a - b);
        if (cols.length > 0) {
          payload.response_cols = cols;
        } else {
          payload.num_responses = 0;
        }
      } else if (fmt === 'exported_csv') {
        payload.num_responses = Math.max(1, Number(modalState.exportedNumResponses) || 1);
      }

      const res = await api.importText(payload);
      await Promise.resolve(ctx.setDesign?.(res.design, res.analyses || []));
      ctx.toast?.(
        bi(
          `Imported "${res.design.name}" (${res.design.rows.length} runs)`,
          `นำเข้า "${res.design.name}" (${res.design.rows.length} แถว) เรียบร้อยแล้ว`
        ),
        'good'
      );
      closeModal();
      ctx.navigate?.('sheet');
    } catch (err) {
      modalState.error = err?.message || String(err);
      modalState.loading = false;
      renderModal();
    }
  }

  function renderModal() {
    const isTabular =
      (modalState.format === 'csv' ||
        modalState.format === 'tsv' ||
        modalState.format === 'xlsx') &&
      modalState.headers.length > 0;

    const colPillsHtml = isTabular
      ? modalState.headers
          .map((h, idx) => {
            const isResp = modalState.responseCols.has(idx);
            return `
              <button
                type="button"
                class="term-chip ${isResp ? 'selected' : ''}"
                data-toggle-col="${idx}"
                title="${escapeHtml(
                  bi(
                    'Click to toggle Factor vs Response column',
                    'คลิกเพื่อสลับระหว่างคอลัมน์ปัจจัย (Factor) และผลตอบสนอง (Response)'
                  )
                )}"
              >
                <span>${escapeHtml(h || `Col ${idx + 1}`)}</span>
                <span class="glass-badge ${isResp ? 'badge-good' : 'badge-neutral'}" style="padding:0 5px;">
                  ${escapeHtml(isResp ? t('common.response') : t('common.factor'))}
                </span>
              </button>
            `;
          })
          .join('')
      : '';

    const previewTableHtml = isTabular
      ? `
        <div class="scientific-surface mt-3">
          <div class="scientific-surface-header">
            <h4 class="scientific-surface-title">
              ${escapeHtml(bi('Column Preview & Response Selection', 'ตัวอย่างตารางและเลือกคอลัมน์ผลตอบสนอง'))}
            </h4>
            <span class="glass-badge badge-primary">
              ${escapeHtml(
                bi(
                  `${modalState.headers.length} columns · ${modalState.responseCols.size} response(s)`,
                  `${modalState.headers.length} คอลัมน์ · ${modalState.responseCols.size} ผลตอบสนอง`
                )
              )}
            </span>
          </div>
          <div class="scientific-surface-body">
            <div class="form-hint mb-2">
              ${escapeHtml(
                bi(
                  'Click any column chip below to mark it as a Response (green) or Factor (neutral):',
                  'คลิกป้ายชื่อคอลัมน์ด้านล่างเพื่อสลับเป็นคอลัมน์ผลตอบสนอง (สีเขียว) หรือปัจจัย:'
                )
              )}
            </div>
            <div class="term-checklist mb-3">${colPillsHtml}</div>
            ${
              modalState.format === 'csv' && looksLikeExportedCsv(modalState.headers)
                ? `
                <label class="flex items-center gap-2 mb-3 text-xs">
                  <input type="checkbox" data-field="useExportedCsv" ${modalState.useExportedCsv ? 'checked' : ''} />
                  <span>${escapeHtml(
                    bi(
                      'Detected LuminaDOE/Design-Expert metadata columns (Std, Run, Block, Point Type) — import preserving metadata',
                      'ตรวจพบคอลัมน์ Std, Run, Block, Point Type — นำเข้าโดยคงโครงสร้างเมทาดาทาเดิม'
                    )
                  )}</span>
                </label>
              `
                : ''
            }
            <div style="max-height:220px;overflow:auto;border:1px solid var(--sci-border);border-radius:var(--radius-sm);">
              <table class="stat-table">
                <thead>
                  <tr>
                    ${modalState.headers
                      .map((h, idx) => {
                        const isResp = modalState.responseCols.has(idx);
                        return `<th style="${
                          isResp ? 'background:var(--sci-header-response);' : 'background:var(--sci-header-factor);'
                        }">${escapeHtml(h || `Col ${idx + 1}`)}</th>`;
                      })
                      .join('')}
                  </tr>
                </thead>
                <tbody>
                  ${modalState.previewRows
                    .slice(0, 8)
                    .map(
                      (r) =>
                        `<tr>${modalState.headers
                          .map((_, idx) => `<td>${escapeHtml(r[idx] ?? '')}</td>`)
                          .join('')}</tr>`
                    )
                    .join('')}
                </tbody>
              </table>
            </div>
          </div>
        </div>
      `
      : '';

    const canSubmit =
      !modalState.loading &&
      (modalState.mode === 'xlsx' || modalState.textContent.trim().length > 0);

    overlay.innerHTML = `
      <div class="glass-modal modal-dialog modal-lg">
        <div class="modal-header">
          <div>
            <h3 class="modal-title">${escapeHtml(t('import.title'))}</h3>
            <div class="text-xs text-muted">${escapeHtml(t('import.subtitle'))}</div>
          </div>
          <button type="button" class="glass-btn glass-btn-ghost glass-btn-icon" data-action="close" aria-label="${escapeHtml(t('common.close'))}">✕</button>
        </div>

        <div class="modal-body">
          ${
            modalState.error
              ? `<div class="alert-critical mb-3"><span class="alert-icon">⚠️</span><div class="alert-content">${escapeHtml(modalState.error)}</div></div>`
              : ''
          }

          <div
            class="glass-card p-4 text-center"
            data-dropzone="true"
            style="border-style:dashed;border-width:1.5px;cursor:pointer;"
          >
            <input
              type="file"
              accept=".doex,.dxpx,.xlsx,.csv,.tsv,.txt,.json,.xml"
              style="display:none;"
              data-file-input="true"
            />
            <div style="font-size:1.4rem;margin-bottom:4px;">📂</div>
            <div style="font-weight:600;">${escapeHtml(t('import.dropHint'))}</div>
            <div class="text-xs text-muted mt-2">
              ${
                modalState.filename
                  ? `${escapeHtml(bi('Selected file:', 'ไฟล์ที่เลือก:'))} <strong>${escapeHtml(modalState.filename)}</strong> (${escapeHtml(modalState.format.toUpperCase())})`
                  : escapeHtml(bi('Drop file here or click to browse', 'ลากไฟล์มาวางที่นี่ หรือคลิกเพื่อเลือกไฟล์'))
              }
            </div>
          </div>

          <div class="form-grid mt-3">
            <div class="form-field">
              <label class="form-label">${escapeHtml(t('wizard.designName'))}</label>
              <input
                type="text"
                class="glass-input"
                data-field="designName"
                value="${escapeHtml(modalState.designName)}"
                placeholder="${escapeHtml(bi('e.g. Imported Experiment', 'เช่น ข้อมูลการทดลองที่นำเข้า'))}"
              />
            </div>
            <div class="form-field">
              <label class="form-label">${escapeHtml(bi('Detected Format', 'รูปแบบไฟล์ที่ตรวจพบ'))}</label>
              <select class="glass-select" data-field="format" ${modalState.mode === 'xlsx' ? 'disabled' : ''}>
                <option value="csv" ${modalState.format === 'csv' ? 'selected' : ''}>CSV (Comma / Semicolon)</option>
                <option value="tsv" ${modalState.format === 'tsv' ? 'selected' : ''}>TSV (Tab / Excel Paste)</option>
                <option value="doex" ${modalState.format === 'doex' ? 'selected' : ''}>LuminaDOE Project (.doex)</option>
                <option value="dxpx" ${modalState.format === 'dxpx' ? 'selected' : ''}>Design-Expert XML (.dxpx)</option>
                ${modalState.mode === 'xlsx' ? '<option value="xlsx" selected>Excel Workbook (.xlsx)</option>' : ''}
              </select>
            </div>
          </div>

          ${
            modalState.mode !== 'xlsx'
              ? `
              <div class="form-field mt-3">
                <label class="form-label">${escapeHtml(bi('Or Paste CSV / TSV / .doex / .dxpx Text', 'หรือวางข้อมูล CSV / TSV / .doex / .dxpx โดยตรง'))}</label>
                <textarea
                  class="glass-textarea mono"
                  data-field="pasteText"
                  rows="4"
                  placeholder="Time,Temp,Yield&#10;80,170,76.5&#10;90,170,78.0"
                >${escapeHtml(modalState.textContent)}</textarea>
              </div>
            `
              : ''
          }

          ${
            modalState.loading
              ? `<div class="flex items-center gap-2 mt-3 text-xs text-muted"><span class="loading-spinner"></span><span>${escapeHtml(t('common.loading'))}</span></div>`
              : ''
          }

          ${previewTableHtml}
        </div>

        <div class="modal-footer">
          <button type="button" class="glass-btn" data-action="close">${escapeHtml(t('common.cancel'))}</button>
          <button type="button" class="glass-btn-primary" data-action="import" ${canSubmit ? '' : 'disabled'}>
            ${modalState.loading ? '<span class="loading-spinner"></span>' : ''}
            <span>${escapeHtml(t('import.action'))}</span>
          </button>
        </div>
      </div>
    `;

    // Wire listeners
    overlay.querySelectorAll('[data-action="close"]').forEach((btn) =>
      btn.addEventListener('click', closeModal)
    );
    overlay.querySelector('[data-action="import"]')?.addEventListener('click', commitImport);

    const dropzone = overlay.querySelector('[data-dropzone="true"]');
    const fileInput = overlay.querySelector('[data-file-input="true"]');
    dropzone?.addEventListener('click', () => fileInput?.click());
    fileInput?.addEventListener('change', (e) => {
      const f = e.target.files?.[0];
      if (f) loadFile(f);
    });
    dropzone?.addEventListener('dragover', (e) => {
      e.preventDefault();
      dropzone.style.borderColor = 'var(--accent-primary)';
    });
    dropzone?.addEventListener('dragleave', () => {
      dropzone.style.borderColor = '';
    });
    dropzone?.addEventListener('drop', (e) => {
      e.preventDefault();
      dropzone.style.borderColor = '';
      const f = e.dataTransfer?.files?.[0];
      if (f) loadFile(f);
    });

    overlay.querySelector('[data-field="designName"]')?.addEventListener('input', (e) => {
      modalState.designName = e.target.value;
    });
    overlay.querySelector('[data-field="format"]')?.addEventListener('change', (e) => {
      modalState.format = e.target.value;
      if (modalState.textContent && (modalState.format === 'csv' || modalState.format === 'tsv')) {
        const delim = modalState.format === 'tsv' ? '\t' : detectDelimiter(modalState.textContent);
        const { headers, previewRows } = parseDelimitedPreview(modalState.textContent, delim);
        modalState.headers = headers;
        modalState.previewRows = previewRows;
        modalState.responseCols = new Set(guessResponseColumnIndices(headers, previewRows));
      }
      renderModal();
    });
    overlay.querySelector('[data-field="pasteText"]')?.addEventListener('change', (e) => {
      parsePastedText(e.target.value);
    });
    overlay.querySelector('[data-field="useExportedCsv"]')?.addEventListener('change', (e) => {
      modalState.useExportedCsv = e.target.checked;
      renderModal();
    });

    overlay.querySelectorAll('[data-toggle-col]').forEach((btn) => {
      btn.addEventListener('click', () => {
        const idx = Number(btn.getAttribute('data-toggle-col'));
        if (modalState.responseCols.has(idx)) {
          modalState.responseCols.delete(idx);
        } else {
          modalState.responseCols.add(idx);
        }
        modalState.exportedNumResponses = Math.max(1, modalState.responseCols.size);
        renderModal();
      });
    });
  }

  document.body.appendChild(overlay);
  renderModal();

  if (opts?.initialFile) {
    loadFile(opts.initialFile);
  }
}

/* ==========================================================================
   Sequential Design Augmentation Modal (Fold-Over, CCD Axial, Centers, Reps)
   ========================================================================== */

export function openAugmentModal(ctx, opts = {}) {
  document.querySelectorAll('.luminadoe-augment-modal').forEach((el) => el.remove());

  const design = ctx.state?.design;
  if (!design || !Array.isArray(design.rows) || design.rows.length === 0) {
    ctx.toast?.(
      bi(
        'Load or create a design with runs before augmenting.',
        'กรุณาสร้างหรือโหลดแผนการทดลองก่อนขยายแผน'
      ),
      'warn'
    );
    return;
  }

  const factors = design.factors || [];
  const rows = design.rows || [];
  const activeRows = rows.filter((r) => !r.ignored);
  const nonCenterActive = activeRows.filter((r) => r.point_type !== 'Center');
  const numericFactors = factors.filter(isNumericFactor);
  const kNum = numericFactors.length;
  const maxBlock = Math.max(1, ...rows.map((r) => Number(r.block) || 1));
  const nextBlock = maxBlock + 1;

  const eligibleSingleFactors = factors.map((f, idx) => ({
    idx,
    factor: f,
    eligible: isNumericFactor(f) || (Array.isArray(f.levels) && f.levels.length === 2),
  }));
  const firstEligibleIdx =
    eligibleSingleFactors.find((x) => x.eligible)?.idx ?? 0;

  const factRowsCount = activeRows.filter((r) => r.point_type === 'Factorial').length;
  const nF = factRowsCount > 0 ? factRowsCount : nonCenterActive.length;
  const existingCenters = activeRows.filter((r) => r.point_type === 'Center').length;
  const defaultCustomAlpha =
    nF > 0 ? Number(Math.pow(nF, 0.25).toFixed(4)) : 1.4142;

  const modalState = {
    mode: nonCenterActive.length > 0 ? 'FoldOverAll' : 'AddCenterPoints',
    factor_index: firstEligibleIdx,
    alpha_mode: 'Rotatable',
    alpha_value: defaultCustomAlpha,
    center_points: 2,
    count: 3,
    copies: 1,
    new_block: true,
    randomize_new_runs: true,
    loading: false,
    error: '',
  };

  const AUGMENT_MODES = [
    {
      id: 'FoldOverAll',
      badge: 'Fold-Over',
      badgeClass: 'badge-primary',
      titleEn: 'Full Fold-Over (All Factors)',
      titleTh: 'Fold-Over ทุกปัจจัย (Full Fold-Over)',
      descEn: 'Reflect all factors into a new block to de-alias Resolution III / IV designs.',
      descTh: 'กลับเครื่องหมายทุกปัจจัยในบล็อกใหม่ เพื่อแยก Alias ของแผน Res III / IV',
    },
    {
      id: 'FoldOverSingle',
      badge: 'Single',
      badgeClass: 'badge-info',
      titleEn: 'Single-Factor Fold-Over',
      titleTh: 'Fold-Over เฉพาะปัจจัยเดียว',
      descEn: 'Flip one selected factor into a new block to clear all 2FIs involving that factor.',
      descTh: 'กลับเครื่องหมายเฉพาะปัจจัยที่เลือกในบล็อกใหม่ เพื่อแยก 2FI ที่เกี่ยวข้อง',
    },
    {
      id: 'AddAxialToCcd',
      badge: 'RSM / CCD',
      badgeClass: 'badge-violet',
      titleEn: 'Augment to CCD (Add Axial Stars)',
      titleTh: 'อัปเกรดเป็น CCD (เพิ่มจุดแกน Axial)',
      descEn: 'Append 2k axial star points + center points in a new block for quadratic curvature.',
      descTh: 'เพิ่มจุดแกน Axial 2k จุดพร้อมจุดศูนย์กลางในบล็อกใหม่สำหรับโมเดลกำลังสอง',
    },
    {
      id: 'AddCenterPoints',
      badge: 'Centers',
      badgeClass: 'badge-good',
      titleEn: 'Add Center Points',
      titleTh: 'เพิ่มจุดศูนย์กลาง (Center Points)',
      descEn: 'Append replicated center runs to test curvature and estimate pure error.',
      descTh: 'เพิ่มจุดศูนย์กลางเพื่อทดสอบความโค้งและประมาณความคลาดเคลื่อนแท้ (Pure Error)',
    },
    {
      id: 'ReplicateRuns',
      badge: 'Replicate',
      badgeClass: 'badge-warn',
      titleEn: 'Replicate Existing Runs',
      titleTh: 'ทำซ้ำการทดลองที่มีอยู่ (Replicate)',
      descEn: 'Append full copy(ies) of all active runs to boost statistical power.',
      descTh: 'เพิ่มชุดทำซ้ำของการทดลองที่ใช้งานอยู่ทั้งหมดเพื่อเพิ่มอำนาจการทดสอบ (Power)',
    },
  ];

  const overlay = document.createElement('div');
  overlay.className = 'modal-overlay luminadoe-augment-modal';
  overlay.setAttribute('role', 'dialog');
  overlay.setAttribute('aria-modal', 'true');

  function closeModal() {
    window.removeEventListener('keydown', onKeyDown);
    overlay.remove();
  }

  function onKeyDown(e) {
    if (e.key === 'Escape') {
      e.preventDefault();
      closeModal();
    }
  }
  window.addEventListener('keydown', onKeyDown);
  overlay.addEventListener('click', (e) => {
    if (e.target === overlay) closeModal();
  });

  function computePreviewAlpha() {
    const cp = Math.max(0, Math.round(Number(modalState.center_points) || 0));
    const totalN = nF + 2 * kNum + existingCenters + cp;
    switch (modalState.alpha_mode) {
      case 'FaceCentered':
        return 1.0;
      case 'Spherical':
        return Math.sqrt(Math.max(1, kNum));
      case 'OrthogonalQuadratic':
        return nF > 0 ? Math.sqrt(0.5 * (Math.sqrt(nF * totalN) - nF)) : 1.0;
      case 'Custom': {
        const v = Number(modalState.alpha_value);
        return Number.isFinite(v) && v > 0 ? v : NaN;
      }
      default:
        return Math.pow(Math.max(1, nF), 0.25);
    }
  }

  function computePreviewInfo() {
    const curTotal = rows.length;
    if (activeRows.length === 0) {
      return {
        valid: false,
        added: 0,
        blockTextEn: `Block ${nextBlock}`,
        blockTextTh: `บล็อก ${nextBlock}`,
        reason: bi(
          'Cannot augment a design with no active (non-ignored) rows.',
          'ไม่สามารถขยายแผนที่ไม่มีแถวใช้งาน (non-ignored) ได้'
        ),
      };
    }

    switch (modalState.mode) {
      case 'FoldOverAll': {
        if (nonCenterActive.length === 0) {
          return {
            valid: false,
            added: 0,
            blockTextEn: `Block ${nextBlock}`,
            blockTextTh: `บล็อก ${nextBlock}`,
            reason: bi(
              'Full Fold-Over requires at least one non-center active run.',
              'Full Fold-Over ต้องมีแถวใช้งานที่ไม่ใช่จุดศูนย์กลางอย่างน้อย 1 แถว'
            ),
          };
        }
        return {
          valid: true,
          added: nonCenterActive.length,
          blockTextEn: `Block ${nextBlock}`,
          blockTextTh: `บล็อก ${nextBlock}`,
          extraEn: `Total runs: ${curTotal} → ${curTotal + nonCenterActive.length}.`,
          extraTh: `จำนวนแถวรวม: ${curTotal} → ${curTotal + nonCenterActive.length} แถว`,
        };
      }

      case 'FoldOverSingle': {
        const chosen = eligibleSingleFactors[Number(modalState.factor_index)];
        if (!chosen || !chosen.eligible) {
          return {
            valid: false,
            added: 0,
            blockTextEn: `Block ${nextBlock}`,
            blockTextTh: `บล็อก ${nextBlock}`,
            reason: bi(
              'Select a numeric or 2-level categoric factor to fold over.',
              'กรุณาเลือกปัจจัยตัวเลขหรือปัจจัยกลุ่ม 2 ระดับ'
            ),
          };
        }
        if (nonCenterActive.length === 0) {
          return {
            valid: false,
            added: 0,
            blockTextEn: `Block ${nextBlock}`,
            blockTextTh: `บล็อก ${nextBlock}`,
            reason: bi(
              'Single-Factor Fold-Over requires at least one non-center active run.',
              'Single-Factor Fold-Over ต้องมีแถวใช้งานที่ไม่ใช่จุดศูนย์กลางอย่างน้อย 1 แถว'
            ),
          };
        }
        const fLabel = `${chosen.factor.id} (${chosen.factor.name})`;
        return {
          valid: true,
          added: nonCenterActive.length,
          blockTextEn: `Block ${nextBlock}`,
          blockTextTh: `บล็อก ${nextBlock}`,
          extraEn: `Reflects factor ${fLabel} · Total runs: ${curTotal} → ${curTotal + nonCenterActive.length}.`,
          extraTh: `กลับเครื่องหมายปัจจัย ${fLabel} · รวม ${curTotal} → ${curTotal + nonCenterActive.length} แถว`,
        };
      }

      case 'AddAxialToCcd': {
        if (kNum < 2) {
          return {
            valid: false,
            added: 0,
            blockTextEn: `Block ${nextBlock}`,
            blockTextTh: `บล็อก ${nextBlock}`,
            reason: bi(
              `Augment to CCD requires at least 2 numeric factors (found ${kNum}).`,
              `การอัปเกรดเป็น CCD ต้องมีปัจจัยตัวเลขอย่างน้อย 2 ปัจจัย (พบ ${kNum})`
            ),
          };
        }
        if (nF === 0) {
          return {
            valid: false,
            added: 0,
            blockTextEn: `Block ${nextBlock}`,
            blockTextTh: `บล็อก ${nextBlock}`,
            reason: bi(
              'Augment to CCD requires at least one non-center active run.',
              'การอัปเกรดเป็น CCD ต้องมีแถวใช้งานที่ไม่ใช่จุดศูนย์กลางอย่างน้อย 1 แถว'
            ),
          };
        }
        const alphaVal = computePreviewAlpha();
        if (!Number.isFinite(alphaVal) || alphaVal <= 0) {
          return {
            valid: false,
            added: 0,
            blockTextEn: `Block ${nextBlock}`,
            blockTextTh: `บล็อก ${nextBlock}`,
            reason: bi(
              'Custom α must be a positive number.',
              'ค่า α กำหนดเองต้องเป็นจำนวนบวก'
            ),
          };
        }
        const cp = Math.max(0, Math.round(Number(modalState.center_points) || 0));
        const added = 2 * kNum + cp;
        const upgradesToCcd = kNum === factors.length;
        return {
          valid: true,
          added,
          blockTextEn: `Block ${nextBlock}`,
          blockTextTh: `บล็อก ${nextBlock}`,
          extraEn: `${2 * kNum} axial (α = ${formatNum(alphaVal, 4)}) + ${cp} center${upgradesToCcd ? ' · Upgrades design kind to CCD' : ''} · Total: ${curTotal} → ${curTotal + added}.`,
          extraTh: `จุดแกน ${2 * kNum} จุด (α = ${formatNum(alphaVal, 4)}) + จุดศูนย์กลาง ${cp}${upgradesToCcd ? ' · อัปเกรดประเภทแผนเป็น CCD' : ''} · รวม ${curTotal} → ${curTotal + added} แถว`,
        };
      }

      case 'AddCenterPoints': {
        if (kNum < 1) {
          return {
            valid: false,
            added: 0,
            blockTextEn: `Block ${modalState.new_block ? nextBlock : maxBlock}`,
            blockTextTh: `บล็อก ${modalState.new_block ? nextBlock : maxBlock}`,
            reason: bi(
              'Center points require at least one numeric factor.',
              'จุดศูนย์กลางต้องมีปัจจัยตัวเลขอย่างน้อย 1 ปัจจัย'
            ),
          };
        }
        const cnt = Math.round(Number(modalState.count) || 0);
        if (cnt < 1) {
          return {
            valid: false,
            added: 0,
            blockTextEn: `Block ${modalState.new_block ? nextBlock : maxBlock}`,
            blockTextTh: `บล็อก ${modalState.new_block ? nextBlock : maxBlock}`,
            reason: bi(
              'Enter at least 1 center point to add.',
              'กรุณาระบุจำนวนจุดศูนย์กลางอย่างน้อย 1 จุด'
            ),
          };
        }
        const blk = modalState.new_block ? nextBlock : maxBlock;
        return {
          valid: true,
          added: cnt,
          blockTextEn: `Block ${blk}`,
          blockTextTh: `บล็อก ${blk}`,
          extraEn: `Total runs: ${curTotal} → ${curTotal + cnt}.`,
          extraTh: `จำนวนแถวรวม: ${curTotal} → ${curTotal + cnt} แถว`,
        };
      }

      case 'ReplicateRuns': {
        const copies = Math.round(Number(modalState.copies) || 0);
        if (copies < 1) {
          return {
            valid: false,
            added: 0,
            blockTextEn: `Block ${nextBlock}`,
            blockTextTh: `บล็อก ${nextBlock}`,
            reason: bi(
              'Specify at least 1 replicate copy.',
              'กรุณาระบุจำนวนชุดทำซ้ำอย่างน้อย 1 ชุด'
            ),
          };
        }
        const added = activeRows.length * copies;
        const blockTextEn = modalState.new_block
          ? copies === 1
            ? `Block ${nextBlock}`
            : `Blocks ${nextBlock}–${nextBlock + copies - 1}`
          : bi('existing block(s)', 'บล็อกเดิม');
        const blockTextTh = modalState.new_block
          ? copies === 1
            ? `บล็อก ${nextBlock}`
            : `บล็อก ${nextBlock}–${nextBlock + copies - 1}`
          : 'บล็อกเดิม';
        return {
          valid: true,
          added,
          blockTextEn,
          blockTextTh,
          extraEn: `${copies} cop${copies === 1 ? 'y' : 'ies'} × ${activeRows.length} active runs · Total: ${curTotal} → ${curTotal + added}.`,
          extraTh: `${copies} ชุด × ${activeRows.length} แถวที่ใช้งาน · รวม ${curTotal} → ${curTotal + added} แถว`,
        };
      }

      default:
        return { valid: false, added: 0, blockTextEn: '', blockTextTh: '', reason: 'Unknown mode' };
    }
  }

  function updatePreviewBanner() {
    const info = computePreviewInfo();
    const box = overlay.querySelector('[data-augment-preview]');
    const submitBtn = overlay.querySelector('[data-action="submit-augment"]');
    if (submitBtn) {
      submitBtn.disabled = modalState.loading || !info.valid;
    }
    if (!box) return;
    if (!info.valid) {
      box.className = 'alert-warning mt-3';
      box.innerHTML = `
        <span class="alert-icon">⚠️</span>
        <div class="alert-content">${escapeHtml(info.reason)}</div>
      `;
    } else {
      box.className = 'alert-info mt-3';
      box.innerHTML = `
        <span class="alert-icon">🧬</span>
        <div class="alert-content">
          <div style="font-weight:600;">
            ${escapeHtml(
              bi(
                `Preview: +${info.added} new run${info.added === 1 ? '' : 's'} will be appended into ${info.blockTextEn}.`,
                `ตัวอย่างผลลัพธ์: จะเพิ่ม ${info.added} แถวใหม่ใน${info.blockTextTh}`
              )
            )}
          </div>
          <div class="text-xs text-muted mt-1">
            ${escapeHtml(bi(info.extraEn, info.extraTh))}
            ${escapeHtml(
              bi(
                ` All ${rows.length} existing runs & measurements remain untouched.`,
                ` ข้อมูลเดิมทั้ง ${rows.length} แถวจะไม่ถูกเปลี่ยนแปลง`
              )
            )}
          </div>
        </div>
      `;
    }
  }

  async function handleSubmit() {
    if (modalState.loading) return;
    const info = computePreviewInfo();
    if (!info.valid) {
      modalState.error = info.reason;
      renderModal();
      return;
    }

    modalState.error = '';
    modalState.loading = true;
    renderModal();

    try {
      const beforeCount = rows.length;
      const payload = {
        table: design,
        mode: modalState.mode,
        factor_index: Number(modalState.factor_index) || 0,
        alpha_mode: modalState.alpha_mode,
        alpha_value: Number(modalState.alpha_value) || 1.41421356,
        center_points: Math.max(0, Math.round(Number(modalState.center_points) || 0)),
        count: Math.max(1, Math.round(Number(modalState.count) || 1)),
        copies: Math.max(1, Math.round(Number(modalState.copies) || 1)),
        new_block: Boolean(modalState.new_block),
        randomize_new_runs: Boolean(modalState.randomize_new_runs),
      };

      const augmented = await api.augmentDesign(payload);
      const addedRows = (augmented.rows || []).slice(beforeCount);
      const addedCount = addedRows.length;
      const addedBlocks = Array.from(
        new Set(addedRows.map((r) => Number(r.block) || 1))
      ).sort((a, b) => a - b);
      const blockStrEn =
        addedBlocks.length === 1
          ? `Block ${addedBlocks[0]}`
          : addedBlocks.length > 1
            ? `Blocks ${addedBlocks[0]}–${addedBlocks[addedBlocks.length - 1]}`
            : info.blockTextEn;
      const blockStrTh =
        addedBlocks.length === 1
          ? `บล็อก ${addedBlocks[0]}`
          : addedBlocks.length > 1
            ? `บล็อก ${addedBlocks[0]}–${addedBlocks[addedBlocks.length - 1]}`
            : info.blockTextTh;

      if (typeof opts?.onApply === 'function') {
        opts.onApply(augmented);
      } else {
        pushUndoSnapshot(ctx.state.design);
        ctx.updateDesign?.((d) => {
          d.kind = augmented.kind;
          d.rows = augmented.rows;
          d.notes = augmented.notes;
        });
      }

      closeModal();
      ctx.toast?.(
        bi(
          `Added ${addedCount} augmented runs in ${blockStrEn}`,
          `เพิ่มการทดลองขยายแผน ${addedCount} แถวใน${blockStrTh}เรียบร้อยแล้ว`
        ),
        'good'
      );
    } catch (err) {
      modalState.error = err?.message || String(err);
      modalState.loading = false;
      renderModal();
    }
  }

  function renderModeOptionsHtml() {
    switch (modalState.mode) {
      case 'FoldOverAll':
        return `
          <div class="text-xs text-muted">
            ${escapeHtml(
              bi(
                `All ${nonCenterActive.length} non-center active run(s) will be reflected across every numeric & 2-level categoric factor and appended into Block ${nextBlock}.`,
                `แถวใช้งานที่ไม่ใช่จุดศูนย์กลางทั้ง ${nonCenterActive.length} แถว จะถูกกลับเครื่องหมายทุกปัจจัยและเพิ่มเข้าในบล็อก ${nextBlock}`
              )
            )}
          </div>
        `;

      case 'FoldOverSingle':
        return `
          <div class="form-grid">
            <div class="form-field" style="grid-column:span 2;">
              <label class="form-label">${escapeHtml(bi('Factor to Fold Over (Reflect)', 'เลือกปัจจัยที่ต้องการกลับเครื่องหมาย'))}</label>
              <select class="glass-select" data-aug-field="factor_index">
                ${eligibleSingleFactors
                  .map(
                    ({ idx, factor, eligible }) => `
                      <option value="${idx}" ${Number(modalState.factor_index) === idx ? 'selected' : ''} ${eligible ? '' : 'disabled'}>
                        ${escapeHtml(factor.id)}: ${escapeHtml(factor.name)}${
                          eligible
                            ? ''
                            : ` (${escapeHtml(bi('requires numeric or 2-level categoric', 'ต้องเป็นตัวเลขหรือกลุ่ม 2 ระดับ'))})`
                        }
                      </option>
                    `
                  )
                  .join('')}
              </select>
            </div>
          </div>
        `;

      case 'AddAxialToCcd':
        return `
          <div class="form-grid">
            <div class="form-field">
              <label class="form-label">${escapeHtml(t('wizard.alphaMode'))}</label>
              <select class="glass-select" data-aug-field="alpha_mode">
                <option value="Rotatable" ${modalState.alpha_mode === 'Rotatable' ? 'selected' : ''}>${escapeHtml(t('wizard.rotatable'))}</option>
                <option value="FaceCentered" ${modalState.alpha_mode === 'FaceCentered' ? 'selected' : ''}>${escapeHtml(t('wizard.faceCentered'))}</option>
                <option value="Spherical" ${modalState.alpha_mode === 'Spherical' ? 'selected' : ''}>${escapeHtml(t('wizard.spherical'))}</option>
                <option value="OrthogonalQuadratic" ${modalState.alpha_mode === 'OrthogonalQuadratic' ? 'selected' : ''}>${escapeHtml(t('wizard.orthogonalQuadratic'))}</option>
                <option value="Custom" ${modalState.alpha_mode === 'Custom' ? 'selected' : ''}>${escapeHtml(t('wizard.customAlpha'))}</option>
              </select>
            </div>
            ${
              modalState.alpha_mode === 'Custom'
                ? `
                  <div class="form-field">
                    <label class="form-label">${escapeHtml(t('wizard.customAlpha'))}</label>
                    <input
                      type="number"
                      step="0.001"
                      min="0.01"
                      class="glass-input num"
                      data-aug-field="alpha_value"
                      value="${escapeHtml(modalState.alpha_value)}"
                    />
                  </div>
                `
                : ''
            }
            <div class="form-field">
              <label class="form-label">${escapeHtml(t('wizard.centerPoints'))}</label>
              <input
                type="number"
                min="0"
                max="20"
                step="1"
                class="glass-input num"
                data-aug-field="center_points"
                value="${escapeHtml(modalState.center_points)}"
              />
              <span class="form-hint">${escapeHtml(
                bi('Center runs added alongside axial stars in the new block.', 'จุดศูนย์กลางเพิ่มเติมพร้อมจุดแกน Axial ในบล็อกใหม่')
              )}</span>
            </div>
          </div>
        `;

      case 'AddCenterPoints':
        return `
          <div class="form-grid">
            <div class="form-field">
              <label class="form-label">${escapeHtml(bi('Number of Center Points', 'จำนวนจุดศูนย์กลางที่เพิ่ม'))}</label>
              <input
                type="number"
                min="1"
                max="30"
                step="1"
                class="glass-input num"
                data-aug-field="count"
                value="${escapeHtml(modalState.count)}"
              />
            </div>
            <div class="form-field">
              <label class="form-label">${escapeHtml(bi('Block Assignment', 'การกำหนดบล็อก'))}</label>
              <label class="flex items-center gap-2" style="min-height:33px;">
                <input type="checkbox" data-aug-bool="new_block" ${modalState.new_block ? 'checked' : ''} />
                <span class="text-xs">${escapeHtml(
                  bi(`Place in new Block ${nextBlock}`, `ใส่ในบล็อกใหม่ (บล็อก ${nextBlock})`)
                )}</span>
              </label>
            </div>
          </div>
        `;

      case 'ReplicateRuns':
        return `
          <div class="form-grid">
            <div class="form-field">
              <label class="form-label">${escapeHtml(bi('Replicate Copies', 'จำนวนชุดทำซ้ำ (Copies)'))}</label>
              <input
                type="number"
                min="1"
                max="10"
                step="1"
                class="glass-input num"
                data-aug-field="copies"
                value="${escapeHtml(modalState.copies)}"
              />
            </div>
            <div class="form-field">
              <label class="form-label">${escapeHtml(bi('Block Assignment', 'การกำหนดบล็อก'))}</label>
              <label class="flex items-center gap-2" style="min-height:33px;">
                <input type="checkbox" data-aug-bool="new_block" ${modalState.new_block ? 'checked' : ''} />
                <span class="text-xs">${escapeHtml(
                  bi(`Put each copy in a new Block`, `แยกแต่ละชุดทำซ้ำเป็นบล็อกใหม่`)
                )}</span>
              </label>
            </div>
          </div>
        `;

      default:
        return '';
    }
  }

  function renderModal() {
    const info = computePreviewInfo();

    overlay.innerHTML = `
      <div class="glass-modal modal-dialog modal-lg">
        <div class="modal-header">
          <div>
            <h3 class="modal-title">🧬 ${escapeHtml(t('sheet.augmentTitle'))}</h3>
            <div class="text-xs text-muted">${escapeHtml(t('sheet.augmentDesc'))}</div>
          </div>
          <button type="button" class="glass-btn glass-btn-ghost glass-btn-icon" data-action="close" aria-label="${escapeHtml(t('common.close'))}">✕</button>
        </div>

        <div class="modal-body">
          ${
            modalState.error
              ? `<div class="alert-critical mb-3"><span class="alert-icon">⚠️</span><div class="alert-content">${escapeHtml(modalState.error)}</div></div>`
              : ''
          }

          <div class="form-label mb-2">${escapeHtml(bi('Augmentation Strategy', 'เลือกรูปแบบการขยายแผนการทดลอง'))}</div>
          <div style="display:grid;grid-template-columns:repeat(auto-fill,minmax(220px,1fr));gap:8px;">
            ${AUGMENT_MODES.map(
              (m) => `
                <button
                  type="button"
                  class="glass-card interactive design-type-card ${modalState.mode === m.id ? 'selected' : ''}"
                  data-augment-mode="${m.id}"
                  style="text-align:left;padding:10px 12px;gap:4px;"
                >
                  <div class="flex items-center justify-between gap-2 w-full">
                    <span style="font-weight:700;font-size:var(--text-xs);color:var(--text-primary);">
                      ${escapeHtml(bi(m.titleEn, m.titleTh))}
                    </span>
                    <span class="glass-badge ${m.badgeClass}">${escapeHtml(m.badge)}</span>
                  </div>
                  <span class="text-xs text-muted" style="line-height:1.35;">
                    ${escapeHtml(bi(m.descEn, m.descTh))}
                  </span>
                </button>
              `
            ).join('')}
          </div>

          <div class="glass-card p-3 mt-3 flex-col gap-3">
            ${renderModeOptionsHtml()}
            <div style="border-top:1px solid var(--glass-border-base);padding-top:10px;">
              <label class="flex items-center gap-2 text-xs" style="cursor:pointer;">
                <input type="checkbox" data-aug-bool="randomize_new_runs" ${modalState.randomize_new_runs ? 'checked' : ''} />
                <span>${escapeHtml(
                  bi(
                    'Randomize New Runs (shuffles run order of appended rows only; existing runs stay fixed)',
                    'สุ่มลำดับแถวการทดลองใหม่ (สุ่มเฉพาะแถวที่เพิ่มใหม่ ไม่กระทบแถวเดิม)'
                  )
                )}</span>
              </label>
            </div>
          </div>

          <div data-augment-preview></div>
        </div>

        <div class="modal-footer">
          <button type="button" class="glass-btn" data-action="close">${escapeHtml(t('common.cancel'))}</button>
          <button type="button" class="glass-btn-primary" data-action="submit-augment" ${modalState.loading || !info.valid ? 'disabled' : ''}>
            ${modalState.loading ? '<span class="loading-spinner"></span>' : '<span>🧬</span>'}
            <span>${escapeHtml(modalState.loading ? t('common.loading') : t('sheet.augmentTitle'))}</span>
          </button>
        </div>
      </div>
    `;

    updatePreviewBanner();

    overlay.querySelectorAll('[data-action="close"]').forEach((btn) =>
      btn.addEventListener('click', closeModal)
    );
    overlay.querySelector('[data-action="submit-augment"]')?.addEventListener('click', handleSubmit);

    overlay.querySelectorAll('[data-augment-mode]').forEach((btn) => {
      btn.addEventListener('click', () => {
        const nextMode = btn.getAttribute('data-augment-mode');
        if (nextMode && nextMode !== modalState.mode) {
          modalState.mode = nextMode;
          modalState.error = '';
          renderModal();
        }
      });
    });

    overlay.querySelectorAll('[data-aug-field]').forEach((el) => {
      const key = el.getAttribute('data-aug-field');
      const evtName = el.tagName === 'SELECT' ? 'change' : 'input';
      el.addEventListener(evtName, (e) => {
        modalState[key] = el.type === 'number' ? Number(e.target.value) : e.target.value;
        if (key === 'alpha_mode') {
          renderModal();
        } else {
          updatePreviewBanner();
        }
      });
    });

    overlay.querySelectorAll('[data-aug-bool]').forEach((el) => {
      const key = el.getAttribute('data-aug-bool');
      el.addEventListener('change', (e) => {
        modalState[key] = e.target.checked;
        updatePreviewBanner();
      });
    });
  }

  document.body.appendChild(overlay);
  renderModal();
}

/* ==========================================================================
   1. renderSummary(container, ctx) — Design -> Summary
   ========================================================================== */

export function renderSummary(container, ctx) {
  const design = ctx.state?.design;
  if (!design) {
    renderEmptyDesignState(container, ctx);
    return () => {};
  }

  syncUndoDesignTracking(design);
  containerRenderGen.set(container, (containerRenderGen.get(container) || 0) + 1);

  const rerender = () => renderSummary(container, ctx);

  const totalRuns = design.rows?.length || 0;
  const ignoredRuns = (design.rows || []).filter((r) => r.ignored).length;
  const activeRuns = totalRuns - ignoredRuns;
  const blocks = getDistinctBlockCount(design.rows);
  const factors = design.factors || [];
  const responses = design.responses || [];
  const numNumeric = factors.filter(isNumericFactor).length;
  const numCategoric = factors.length - numNumeric;

  // Compute per-factor observed ranges
  const factorObsStats = factors.map((f, fi) => {
    const activeVals = (design.rows || [])
      .filter((r) => !r.ignored)
      .map((r) => r.factors?.[fi]);
    if (isNumericFactor(f)) {
      const nums = activeVals.map(Number).filter(Number.isFinite);
      if (!nums.length) return '—';
      const mn = Math.min(...nums);
      const mx = Math.max(...nums);
      return `${formatNum(mn, 3, { trimZeros: true })} .. ${formatNum(mx, 3, { trimZeros: true })}`;
    }
    const unique = new Set(activeVals.map((v) => String(v ?? '')));
    return `${unique.size} ${bi('levels used', 'ระดับที่ใช้')}`;
  });

  // Compute per-response summary stats
  const respStats = responses.map((resp, ri) => {
    const vals = (design.rows || [])
      .filter((r) => !r.ignored)
      .map((r) => r.responses?.[ri])
      .filter((v) => v !== null && v !== undefined && Number.isFinite(Number(v)))
      .map(Number);
    const n = vals.length;
    if (!n) {
      return { n: 0, min: null, max: null, mean: null, ratio: null };
    }
    const min = Math.min(...vals);
    const max = Math.max(...vals);
    const mean = vals.reduce((a, b) => a + b, 0) / n;
    const ratio = min > 0 ? max / min : null;
    return { n, min, max, mean, ratio };
  });

  const missingRespTotal = responses.reduce(
    (sum, _, ri) => sum + Math.max(0, activeRuns - respStats[ri].n),
    0
  );

  container.innerHTML = `
    <div class="stage-content">
      <div class="view-header">
        <div>
          <div class="flex items-center gap-2 flex-wrap">
            <h1 class="view-title">${escapeHtml(t('nav.summary'))}</h1>
            <span class="glass-badge badge-primary">${escapeHtml(formatDesignKind(design.kind))}</span>
          </div>
          <p class="view-subtitle">
            ${escapeHtml(
              bi(
                'Inspect and edit factor definitions, response variables, and study structure before evaluation or ANOVA.',
                'ตรวจสอบและแก้ไขรายละเอียดปัจจัย ตัวแปรผลตอบสนอง และโครงสร้างแผนการทดลองก่อนประเมินหรือวิเคราะห์ ANOVA'
              )
            )}
          </p>
        </div>
        <div class="view-actions">
          <button type="button" class="glass-btn" data-nav="sheet">
            <span>📊</span>
            <span>${escapeHtml(bi('Go to Design Sheet', 'ไปที่ตารางการทดลอง'))}</span>
          </button>
          <button type="button" class="glass-btn" data-nav="evaluation">
            <span>🎯</span>
            <span>${escapeHtml(t('eval.runEval'))}</span>
          </button>
          <button type="button" class="glass-btn-primary" data-nav="analysis" ${responses.length ? '' : 'disabled'}>
            <span>⚡</span>
            <span>${escapeHtml(bi('Start Analysis', 'เริ่มการวิเคราะห์ ANOVA'))}</span>
          </button>
        </div>
      </div>

      <!-- Editable Study Name Strip -->
      <div class="glass-panel p-3 flex items-center justify-between gap-3 flex-wrap">
        <div class="flex items-center gap-3" style="flex:1;min-width:260px;">
          <label class="form-label" style="white-space:nowrap;">${escapeHtml(t('wizard.designName'))}</label>
          <input
            type="text"
            class="glass-input"
            data-summary-name="true"
            value="${escapeHtml(design.name || '')}"
            style="max-width:440px;font-weight:600;"
          />
        </div>
        <div class="flex items-center gap-2">
          <button type="button" class="glass-btn glass-btn-sm" data-nav="notes">
            <span>📝</span>
            <span>${escapeHtml(t('nav.notes'))}</span>
          </button>
          <button type="button" class="glass-btn glass-btn-sm" data-nav="wizard">
            <span>✨</span>
            <span>${escapeHtml(t('ribbon.newDesign'))}</span>
          </button>
        </div>
      </div>

      <!-- KPI Metric Cards -->
      <div class="kpi-grid">
        <div class="glass-card kpi-card kpi-primary">
          <span class="kpi-label">${escapeHtml(bi('Design Type', 'ประเภทแผน'))}</span>
          <span class="kpi-value" style="font-size:1.0rem;font-family:var(--font-sans);">${escapeHtml(formatDesignKind(design.kind))}</span>
          <span class="kpi-sub">${escapeHtml(design.kind)}</span>
        </div>
        <div class="glass-card kpi-card">
          <span class="kpi-label">${escapeHtml(bi('Total Runs', 'จำนวนการทดลอง'))}</span>
          <span class="kpi-value">${totalRuns}</span>
          <span class="kpi-sub">${escapeHtml(t('app.runsCount', { count: totalRuns }))}</span>
        </div>
        <div class="glass-card kpi-card kpi-good">
          <span class="kpi-label">${escapeHtml(bi('Active Runs', 'แถวที่ใช้งาน'))}</span>
          <span class="kpi-value">${activeRuns}</span>
          <span class="kpi-sub">${totalRuns ? `${((activeRuns / totalRuns) * 100).toFixed(0)}%` : '0%'}</span>
        </div>
        <div class="glass-card kpi-card ${ignoredRuns > 0 ? 'kpi-warn' : ''}">
          <span class="kpi-label">${escapeHtml(bi('Ignored Runs', 'แถวที่ยกเว้น'))}</span>
          <span class="kpi-value">${ignoredRuns}</span>
          <span class="kpi-sub">${escapeHtml(ignoredRuns > 0 ? bi('Excluded from fits', 'ยกเว้นจากการคำนวณ') : bi('All runs active', 'ใช้ทุกแถว'))}</span>
        </div>
        <div class="glass-card kpi-card">
          <span class="kpi-label">${escapeHtml(t('wizard.blocks'))}</span>
          <span class="kpi-value">${blocks}</span>
          <span class="kpi-sub">${escapeHtml(blocks > 1 ? bi('Blocked study', 'มีการแบ่งบล็อก') : bi('Unblocked', 'ไม่แบ่งบล็อก'))}</span>
        </div>
        <div class="glass-card kpi-card">
          <span class="kpi-label">${escapeHtml(bi('Factors', 'ปัจจัย'))}</span>
          <span class="kpi-value">${factors.length}</span>
          <span class="kpi-sub">${numNumeric} ${escapeHtml(bi('Num', 'ตัวเลข'))} · ${numCategoric} ${escapeHtml(bi('Cat', 'กลุ่ม'))}</span>
        </div>
        <div class="glass-card kpi-card ${missingRespTotal > 0 ? 'kpi-warn' : 'kpi-good'}">
          <span class="kpi-label">${escapeHtml(bi('Responses', 'ผลตอบสนอง'))}</span>
          <span class="kpi-value">${responses.length}</span>
          <span class="kpi-sub">${escapeHtml(
            missingRespTotal > 0
              ? bi(`${missingRespTotal} missing cells`, `ว่าง ${missingRespTotal} ช่อง`)
              : bi('Complete measurements', 'กรอกข้อมูลครบถ้วน')
          )}</span>
        </div>
      </div>

      <!-- Factor Definitions Table -->
      <div class="scientific-surface">
        <div class="scientific-surface-header">
          <h3 class="scientific-surface-title">
            <span>🎛️</span>
            <span>${escapeHtml(t('notes.factorSummary'))}</span>
            <span class="glass-badge badge-primary">${factors.length}</span>
          </h3>
          <span class="text-xs text-muted">
            ${escapeHtml(
              bi(
                'Editing Low / High updates factor coding [-1, +1] immediately.',
                'การแก้ไขค่าต่ำสุด/สูงสุดจะอัปเดตการเข้ารหัส [-1, +1] ทันที'
              )
            )}
          </span>
        </div>
        <div class="stat-table-wrap">
          <table class="stat-table">
            <thead>
              <tr>
                <th style="width:64px;">${escapeHtml(t('wizard.id'))}</th>
                <th>${escapeHtml(t('wizard.name'))}</th>
                <th style="width:120px;">${escapeHtml(t('wizard.units'))}</th>
                <th style="width:110px;">${escapeHtml(t('wizard.type'))}</th>
                <th>${escapeHtml(bi('Low (-1) / Categoric Levels', 'ต่ำสุด (-1) / ระดับเชิงกลุ่ม'))}</th>
                <th style="width:140px;">${escapeHtml(t('wizard.high'))}</th>
                <th class="num" style="width:165px;">${escapeHtml(bi('Observed in Sheet', 'ช่วงค่าจริงในตาราง'))}</th>
              </tr>
            </thead>
            <tbody>
              ${factors
                .map((f, fi) => {
                  const isNum = isNumericFactor(f);
                  return `
                    <tr>
                      <td><span class="factor-control-code">${escapeHtml(f.id)}</span></td>
                      <td>
                        <input
                          type="text"
                          class="glass-input sm"
                          data-factor-field="name"
                          data-factor-idx="${fi}"
                          value="${escapeHtml(f.name)}"
                        />
                      </td>
                      <td>
                        <input
                          type="text"
                          class="glass-input sm"
                          data-factor-field="units"
                          data-factor-idx="${fi}"
                          value="${escapeHtml(f.units || '')}"
                          placeholder="—"
                        />
                      </td>
                      <td>
                        <span class="glass-badge ${isNum ? 'badge-primary' : 'badge-violet'}">
                          ${escapeHtml(isNum ? t('wizard.numeric') : t('wizard.categoric'))}
                        </span>
                      </td>
                      ${
                        isNum
                          ? `
                            <td>
                              <input
                                type="number"
                                step="any"
                                class="glass-input sm num"
                                data-factor-field="low"
                                data-factor-idx="${fi}"
                                value="${escapeHtml(f.low)}"
                              />
                            </td>
                            <td>
                              <input
                                type="number"
                                step="any"
                                class="glass-input sm num"
                                data-factor-field="high"
                                data-factor-idx="${fi}"
                                value="${escapeHtml(f.high)}"
                              />
                            </td>
                          `
                          : `
                            <td>
                              <input
                                type="text"
                                class="glass-input sm"
                                data-factor-field="levels"
                                data-factor-idx="${fi}"
                                value="${escapeHtml((f.levels || []).join(', '))}"
                                placeholder="L1, L2, L3"
                              />
                            </td>
                            <td class="text-xs text-muted">
                              ${(f.levels || []).length} ${escapeHtml(bi('levels', 'ระดับ'))}
                            </td>
                          `
                      }
                      <td class="num text-muted">${escapeHtml(factorObsStats[fi])}</td>
                    </tr>
                  `;
                })
                .join('')}
            </tbody>
          </table>
        </div>
      </div>

      <!-- Response Definitions Table -->
      <div class="scientific-surface">
        <div class="scientific-surface-header">
          <h3 class="scientific-surface-title">
            <span>📈</span>
            <span>${escapeHtml(t('notes.responseSummary'))}</span>
            <span class="glass-badge badge-good">${responses.length}</span>
          </h3>
          <button type="button" class="glass-btn glass-btn-sm glass-btn-success" data-action="add-response">
            ${escapeHtml(t('wizard.addResponse'))}
          </button>
        </div>
        <div class="stat-table-wrap">
          <table class="stat-table">
            <thead>
              <tr>
                <th style="width:64px;">${escapeHtml(t('wizard.id'))}</th>
                <th>${escapeHtml(t('wizard.name'))}</th>
                <th style="width:120px;">${escapeHtml(t('wizard.units'))}</th>
                <th class="num" style="width:76px;">Obs (n)</th>
                <th class="num" style="width:105px;">${escapeHtml(t('common.min'))}</th>
                <th class="num" style="width:105px;">${escapeHtml(t('common.max'))}</th>
                <th class="num" style="width:105px;">${escapeHtml(t('anova.mean'))}</th>
                <th class="num" style="width:105px;">Max/Min</th>
                <th style="width:150px;text-align:right;">${escapeHtml(bi('Actions', 'จัดการ'))}</th>
              </tr>
            </thead>
            <tbody>
              ${
                responses.length
                  ? responses
                      .map((r, ri) => {
                        const st = respStats[ri];
                        const ratioHigh = st.ratio !== null && st.ratio > 10;
                        return `
                          <tr>
                            <td><span class="glass-badge badge-good mono">${escapeHtml(r.id)}</span></td>
                            <td>
                              <input
                                type="text"
                                class="glass-input sm"
                                data-resp-field="name"
                                data-resp-idx="${ri}"
                                value="${escapeHtml(r.name)}"
                              />
                            </td>
                            <td>
                              <input
                                type="text"
                                class="glass-input sm"
                                data-resp-field="units"
                                data-resp-idx="${ri}"
                                value="${escapeHtml(r.units || '')}"
                                placeholder="—"
                              />
                            </td>
                            <td class="num">${st.n} / ${activeRuns}</td>
                            <td class="num">${formatNum(st.min, 4, { trimZeros: true })}</td>
                            <td class="num">${formatNum(st.max, 4, { trimZeros: true })}</td>
                            <td class="num">${formatNum(st.mean, 4, { trimZeros: true })}</td>
                            <td class="num">
                              ${
                                st.ratio !== null
                                  ? `<span class="${ratioHigh ? 'glass-badge badge-warn' : ''}">${formatNum(st.ratio, 2)}</span>`
                                  : '—'
                              }
                            </td>
                            <td style="text-align:right;white-space:nowrap;">
                              <button
                                type="button"
                                class="glass-btn glass-btn-sm"
                                data-analyze-resp="${ri}"
                              >
                                ${escapeHtml(bi('Analyze', 'วิเคราะห์'))}
                              </button>
                              <button
                                type="button"
                                class="glass-btn glass-btn-sm glass-btn-danger"
                                data-delete-resp="${ri}"
                                ${responses.length <= 1 ? 'disabled' : ''}
                                title="${escapeHtml(t('wizard.remove'))}"
                              >
                                ✕
                              </button>
                            </td>
                          </tr>
                        `;
                      })
                      .join('')
                  : `<tr><td colspan="9" class="text-center text-muted p-4">${escapeHtml(t('common.noData'))}</td></tr>`
              }
            </tbody>
          </table>
        </div>
      </div>

      ${
        design.notes
          ? `
          <div class="glass-card p-3 flex justify-between gap-3" style="align-items:flex-start;">
            <div>
              <div class="form-label mb-2">${escapeHtml(t('nav.notes'))}</div>
              <div class="text-xs text-muted" style="white-space:pre-wrap;">${escapeHtml(
                design.notes.length > 360 ? `${design.notes.slice(0, 360)}…` : design.notes
              )}</div>
            </div>
            <button type="button" class="glass-btn glass-btn-sm" data-nav="notes">
              ${escapeHtml(bi('Edit Notes →', 'แก้ไขบันทึก →'))}
            </button>
          </div>
        `
          : ''
      }
    </div>
  `;

  // Navigation buttons
  container.querySelectorAll('[data-nav]').forEach((btn) => {
    btn.addEventListener('click', () => {
      const target = btn.getAttribute('data-nav');
      if (target === 'analysis') {
        ctx.navigate?.('analysis', { responseIdx: 0 });
      } else {
        ctx.navigate?.(target);
      }
    });
  });

  // Design Name edit
  container.querySelector('[data-summary-name="true"]')?.addEventListener('change', (e) => {
    const val = e.target.value.trim();
    if (!val) return;
    pushUndoSnapshot(ctx.state.design);
    ctx.updateDesign?.((d) => {
      d.name = val;
    });
  });

  // Factor definition edits
  container.querySelectorAll('[data-factor-field]').forEach((input) => {
    input.addEventListener('change', (e) => {
      const field = input.getAttribute('data-factor-field');
      const idx = Number(input.getAttribute('data-factor-idx'));
      const current = ctx.state?.design?.factors?.[idx];
      if (!current) return;

      if (field === 'low' || field === 'high') {
        const parsed = Number(e.target.value);
        if (!Number.isFinite(parsed)) {
          ctx.toast?.(bi('Value must be a finite number.', 'ค่าต้องเป็นตัวเลขที่ถูกต้อง'), 'error');
          e.target.value = current[field];
          return;
        }
        const nextLow = field === 'low' ? parsed : current.low;
        const nextHigh = field === 'high' ? parsed : current.high;
        if (nextLow >= nextHigh) {
          ctx.toast?.(
            bi('Low (-1) must be strictly less than High (+1).', 'ค่าต่ำสุด (-1) ต้องน้อยกว่าค่าสูงสุด (+1)'),
            'error'
          );
          e.target.value = current[field];
          return;
        }
        pushUndoSnapshot(ctx.state.design);
        safeUpdateAndMaybeRerender(
          container,
          ctx,
          (d) => {
            d.factors[idx][field] = parsed;
          },
          null
        );
      } else if (field === 'levels') {
        const levels = e.target.value
          .split(',')
          .map((s) => s.trim())
          .filter(Boolean);
        const unique = Array.from(new Set(levels));
        if (unique.length < 2) {
          ctx.toast?.(
            bi('Categoric factor requires at least 2 distinct levels.', 'ปัจจัยเชิงกลุ่มต้องมีอย่างน้อย 2 ระดับที่ไม่ซ้ำกัน'),
            'error'
          );
          e.target.value = (current.levels || []).join(', ');
          return;
        }
        pushUndoSnapshot(ctx.state.design);
        safeUpdateAndMaybeRerender(
          container,
          ctx,
          (d) => {
            const oldLevels = d.factors[idx].levels || [];
            d.factors[idx].levels = unique;
            // Remap any row whose old level index was renamed
            for (const row of d.rows || []) {
              const curVal = String(row.factors[idx] ?? '');
              if (!unique.includes(curVal)) {
                const oldIdx = oldLevels.indexOf(curVal);
                row.factors[idx] =
                  oldIdx >= 0 && oldIdx < unique.length ? unique[oldIdx] : unique[0];
              }
            }
          },
          rerender
        );
      } else {
        const strVal = e.target.value.trim();
        if (field === 'name' && !strVal) {
          e.target.value = current.name;
          return;
        }
        pushUndoSnapshot(ctx.state.design);
        safeUpdateAndMaybeRerender(
          container,
          ctx,
          (d) => {
            d.factors[idx][field] = strVal;
          },
          null
        );
      }
    });
  });

  // Response definition edits
  container.querySelectorAll('[data-resp-field]').forEach((input) => {
    input.addEventListener('change', (e) => {
      const field = input.getAttribute('data-resp-field');
      const idx = Number(input.getAttribute('data-resp-idx'));
      const current = ctx.state?.design?.responses?.[idx];
      if (!current) return;
      const val = e.target.value.trim();
      if (field === 'name' && !val) {
        e.target.value = current.name;
        return;
      }
      pushUndoSnapshot(ctx.state.design);
      safeUpdateAndMaybeRerender(
        container,
        ctx,
        (d) => {
          d.responses[idx][field] = val;
        },
        null
      );
    });
  });

  // Add Response
  container.querySelector('[data-action="add-response"]')?.addEventListener('click', () => {
    pushUndoSnapshot(ctx.state.design);
    safeUpdateAndMaybeRerender(
      container,
      ctx,
      (d) => {
        const nextNum = (d.responses?.length || 0) + 1;
        let id = `R${nextNum}`;
        const existingIds = new Set((d.responses || []).map((r) => r.id));
        let suffix = nextNum;
        while (existingIds.has(id)) {
          suffix += 1;
          id = `R${suffix}`;
        }
        d.responses.push({
          id,
          name: `Response ${suffix}`,
          units: '',
        });
        for (const row of d.rows || []) {
          if (!Array.isArray(row.responses)) row.responses = [];
          row.responses.push(null);
        }
      },
      rerender
    );
    ctx.toast?.(bi('Added new response column.', 'เพิ่มคอลัมน์ผลตอบสนองใหม่แล้ว'), 'good');
  });

  // Analyze Response button
  container.querySelectorAll('[data-analyze-resp]').forEach((btn) => {
    btn.addEventListener('click', () => {
      const ri = Number(btn.getAttribute('data-analyze-resp'));
      ctx.navigate?.('analysis', { responseIdx: ri });
    });
  });

  // Delete Response
  container.querySelectorAll('[data-delete-resp]').forEach((btn) => {
    btn.addEventListener('click', () => {
      const ri = Number(btn.getAttribute('data-delete-resp'));
      const resps = ctx.state?.design?.responses || [];
      if (resps.length <= 1) return;
      const removedName = resps[ri]?.name || `R${ri + 1}`;
      pushUndoSnapshot(ctx.state.design);
      safeUpdateAndMaybeRerender(
        container,
        ctx,
        (d) => {
          d.responses.splice(ri, 1);
          for (const row of d.rows || []) {
            if (Array.isArray(row.responses)) {
              row.responses.splice(ri, 1);
            }
          }
        },
        rerender
      );
      ctx.toast?.(
        bi(`Removed response "${removedName}".`, `ลบผลตอบสนอง "${removedName}" แล้ว`),
        'info'
      );
    });
  });

  return () => {};
}

/* ==========================================================================
   2. renderSheet(container, ctx) — Interactive Spreadsheet Design Sheet
   ========================================================================== */

export function renderSheet(container, ctx) {
  // Tear down any previous renderSheet listeners attached to this container
  // (prevents duplicate global/grid listeners across internal rerender() calls).
  const prevCleanup = containerSheetCleanup.get(container);
  if (typeof prevCleanup === 'function') {
    containerSheetCleanup.delete(container);
    prevCleanup();
  }

  const design = ctx.state?.design;
  if (!design) {
    renderEmptyDesignState(container, ctx);
    return () => {};
  }

  syncUndoDesignTracking(design);
  containerRenderGen.set(container, (containerRenderGen.get(container) || 0) + 1);

  const rerender = () => renderSheet(container, ctx);

  const factors = design.factors || [];
  const responses = design.responses || [];
  const rows = design.rows || [];

  // Single-pass ignored count & sort order detection (zero intermediate arrays)
  let ignoredCount = 0;
  let isSortedByStd = true;
  let isSortedByRun = rows.length > 1;
  for (let i = 0; i < rows.length; i++) {
    const r = rows[i];
    if (r.ignored) ignoredCount += 1;
    if (i > 0) {
      const prev = rows[i - 1];
      if ((prev.std_order ?? 0) > (r.std_order ?? 0)) isSortedByStd = false;
      if ((prev.run_order ?? 0) > (r.run_order ?? 0)) isSortedByRun = false;
    }
  }
  if (isSortedByStd) isSortedByRun = false;
  const activeCount = rows.length - ignoredCount;

  // Cached DOM refs populated right after container.innerHTML assignment
  let gridTable = null;
  let actEl = null;
  let ignEl = null;
  let undoBtn = null;
  let undoBadge = null;
  let redoBtn = null;

  function commitStructuralEdit(mutator) {
    pushUndoSnapshot(ctx.state.design);
    safeUpdateAndMaybeRerender(container, ctx, mutator, rerender);
  }

  function applyCellValue(d, entry, value) {
    const row = d.rows?.[entry.rowIdx];
    if (!row) return false;
    switch (entry.target) {
      case 'factor':
        if (!Array.isArray(row.factors)) row.factors = [];
        row.factors[entry.fieldIdx] = value;
        return true;
      case 'response':
        if (!Array.isArray(row.responses)) row.responses = [];
        row.responses[entry.fieldIdx] = value;
        return true;
      case 'note':
        row.note = value ?? '';
        return true;
      case 'block':
        row.block = value;
        return true;
      case 'ignored':
        row.ignored = Boolean(value);
        return true;
      default:
        return false;
    }
  }

  function syncCellDeltaToDom(entry, value) {
    const tbody = gridTable?.tBodies?.[0];
    const rowCount = ctx.state?.design?.rows?.length ?? 0;
    if (!tbody || tbody.rows.length !== rowCount) return false;

    const tr = tbody.rows[entry.rowIdx];
    if (!tr || Number(tr.getAttribute('data-row-idx')) !== entry.rowIdx) return false;

    switch (entry.target) {
      case 'ignored': {
        const cb = tr.querySelector(`[data-toggle-ignore="${entry.rowIdx}"]`);
        if (!cb) return false;
        const flag = Boolean(value);
        cb.checked = flag;
        tr.classList.toggle('row-ignored', flag);
        return true;
      }
      case 'block': {
        const inp = tr.querySelector(`[data-block-input="${entry.rowIdx}"]`);
        if (!inp) return false;
        inp.value = String(value ?? 1);
        return true;
      }
      case 'factor': {
        const el = tr.querySelector(
          `[data-grid-cell="true"][data-cell-kind="factor"][data-field-idx="${entry.fieldIdx}"]`
        );
        if (!el) return false;
        el.value = el.tagName === 'SELECT' ? String(value ?? '') : formatCellNum(value);
        return true;
      }
      case 'response': {
        const el = tr.querySelector(
          `[data-grid-cell="true"][data-cell-kind="response"][data-field-idx="${entry.fieldIdx}"]`
        );
        if (!el) return false;
        el.value = formatCellNum(value);
        return true;
      }
      case 'note': {
        const el = tr.querySelector('[data-grid-cell="true"][data-cell-kind="note"]');
        if (!el) return false;
        el.value = String(value ?? '');
        return true;
      }
      default:
        return false;
    }
  }

  function commitCellEdit(delta) {
    if (delta.prev === delta.next) return;
    pushUndoCellDelta(delta);
    // Avoid blowing away keyboard focus on single-cell edits while syncing Undo count
    const nextGen = (containerRenderGen.get(container) || 0) + 1;
    containerRenderGen.set(container, nextGen);
    ctx.updateDesign?.((d) => {
      applyCellValue(d, delta, delta.next);
    });
    trackedDesignRef = ctx.state?.design || null;
    updateInlineCounters();
  }

  function updateInlineCounters() {
    const d = ctx.state?.design;
    if (!d) return;
    const rowsArr = d.rows || [];
    const total = rowsArr.length;
    let ign = 0;
    for (let i = 0; i < total; i++) {
      if (rowsArr[i].ignored) ign += 1;
    }
    const act = total - ign;
    if (actEl) actEl.textContent = t('sheet.activeRuns', { active: act, total });
    if (ignEl) {
      ignEl.textContent = t('sheet.ignoredRuns', { count: ign });
      ignEl.className = `glass-badge ${ign > 0 ? 'badge-warn' : 'badge-neutral'}`;
    }
    if (undoBtn) {
      undoBtn.disabled = undoStack.length === 0;
      if (undoBadge) undoBadge.textContent = undoStack.length > 0 ? `(${undoStack.length})` : '';
    }
    if (redoBtn) {
      redoBtn.disabled = redoStack.length === 0;
    }
  }

  function applyCellHistoryStep(entry, isUndo) {
    const val = isUndo ? entry.prev : entry.next;
    let applied = false;
    const nextGen = (containerRenderGen.get(container) || 0) + 1;
    containerRenderGen.set(container, nextGen);
    ctx.updateDesign?.((d) => {
      applied = applyCellValue(d, entry, val);
    });
    trackedDesignRef = ctx.state?.design || null;

    if (containerRenderGen.get(container) === nextGen && container.isConnected) {
      if (!applied || !syncCellDeltaToDom(entry, val)) {
        rerender();
      } else {
        updateInlineCounters();
      }
    }
  }

  function applyUndo() {
    if (!undoStack.length || !ctx.state?.design) return;
    const entry = undoStack.pop();
    if (entry?.kind === 'cell') {
      redoStack.push(entry);
      applyCellHistoryStep(entry, true);
    } else {
      const snapDesign = entry?.kind === 'snapshot' ? entry.design : entry;
      redoStack.push({
        kind: 'snapshot',
        design: deepClone(ctx.state.design),
      });
      safeUpdateAndMaybeRerender(
        container,
        ctx,
        (d) => {
          Object.assign(d, snapDesign);
        },
        rerender
      );
    }
    ctx.toast?.(bi('Undid last sheet edit.', 'ย้อนกลับการแก้ไขล่าสุดแล้ว'), 'info');
  }

  function applyRedo() {
    if (!redoStack.length || !ctx.state?.design) return;
    const entry = redoStack.pop();
    if (entry?.kind === 'cell') {
      undoStack.push(entry);
      if (undoStack.length > MAX_UNDO_HISTORY) {
        undoStack.shift();
      }
      applyCellHistoryStep(entry, false);
    } else {
      const snapDesign = entry?.kind === 'snapshot' ? entry.design : entry;
      undoStack.push({
        kind: 'snapshot',
        design: deepClone(ctx.state.design),
      });
      if (undoStack.length > MAX_UNDO_HISTORY) {
        undoStack.shift();
      }
      safeUpdateAndMaybeRerender(
        container,
        ctx,
        (d) => {
          Object.assign(d, snapDesign);
        },
        rerender
      );
    }
    ctx.toast?.(bi('Redid sheet edit.', 'ทำซ้ำการแก้ไขแล้ว'), 'info');
  }

  function buildDesignTsv() {
    const d = ctx.state?.design;
    if (!d) return '';
    const hdr = [
      'Std',
      'Run',
      'Block',
      'Point Type',
      ...(d.factors || []).map((f) => (f.units ? `${f.id}:${f.name} (${f.units})` : `${f.id}:${f.name}`)),
      ...(d.responses || []).map((r) => (r.units ? `${r.id}:${r.name} (${r.units})` : `${r.id}:${r.name}`)),
      'Ignored',
      'Note',
    ];
    const lines = [hdr.join('\t')];
    for (const row of d.rows || []) {
      const cols = [
        row.std_order ?? '',
        row.run_order ?? '',
        row.block ?? 1,
        row.point_type ?? 'Custom',
        ...(d.factors || []).map((_, fi) => row.factors?.[fi] ?? ''),
        ...(d.responses || []).map((_, ri) =>
          row.responses?.[ri] === null || row.responses?.[ri] === undefined ? '' : row.responses[ri]
        ),
        row.ignored ? 'TRUE' : 'FALSE',
        String(row.note || '').replace(/[\t\r\n]+/g, ' '),
      ];
      lines.push(cols.join('\t'));
    }
    return lines.join('\n');
  }

  // Ordered list of editable columns per row for multi-cell Excel TSV paste:
  // [ { kind: 'factor', idx: 0 }, ..., { kind: 'response', idx: 0 }, ..., { kind: 'note', idx: 0 } ]
  const editableCols = [
    ...factors.map((_, fi) => ({ kind: 'factor', idx: fi })),
    ...responses.map((_, ri) => ({ kind: 'response', idx: ri })),
    { kind: 'note', idx: 0 },
  ];

  function applyTsvPaste(rawText, startRowIdx = 0, startColPos = factors.length) {
    const clean = String(rawText || '').replace(/\r\n/g, '\n').replace(/\r/g, '\n');
    const lines = clean.split('\n');
    // Remove single trailing empty line added by Excel copy
    while (lines.length > 1 && lines[lines.length - 1] === '') {
      lines.pop();
    }
    if (!lines.length || (lines.length === 1 && lines[0] === '')) return 0;

    const matrix = lines.map((line) => line.split('\t'));
    let pastedCells = 0;
    let invalidCells = 0;

    commitStructuralEdit((d) => {
      const fList = d.factors || [];
      const rList = d.responses || [];
      const maxCols = fList.length + rList.length + 1;

      for (let rOff = 0; rOff < matrix.length; rOff++) {
        const targetRowIdx = startRowIdx + rOff;
        if (targetRowIdx >= d.rows.length) {
          // If pasting from factor col 0, allow auto-appending new Custom rows;
          // otherwise clamp to existing design rows to avoid bogus blank factors.
          if (startColPos === 0 && matrix[rOff].length >= fList.length) {
            const nextOrder = d.rows.length + 1;
            d.rows.push({
              std_order: nextOrder,
              run_order: nextOrder,
              block: 1,
              point_type: 'Custom',
              factors: fList.map((f) =>
                isNumericFactor(f) ? 0.5 * (f.low + f.high) : f.levels?.[0] || ''
              ),
              responses: rList.map(() => null),
              ignored: false,
              note: '',
            });
          } else {
            break;
          }
        }

        const row = d.rows[targetRowIdx];
        const rowCells = matrix[rOff];

        for (let cOff = 0; cOff < rowCells.length; cOff++) {
          const colPos = startColPos + cOff;
          if (colPos >= maxCols) break;
          const rawVal = rowCells[cOff];

          if (colPos < fList.length) {
            const fDef = fList[colPos];
            if (isNumericFactor(fDef)) {
              const parsed = parseNullableNumber(rawVal);
              if (parsed.ok && parsed.value !== null) {
                row.factors[colPos] = parsed.value;
                pastedCells += 1;
              } else if (String(rawVal).trim() !== '') {
                invalidCells += 1;
              }
            } else {
              const trimmed = String(rawVal || '').trim();
              if (trimmed) {
                const matched = (fDef.levels || []).find(
                  (lv) => lv.toLowerCase() === trimmed.toLowerCase()
                );
                if (matched) {
                  row.factors[colPos] = matched;
                  pastedCells += 1;
                } else {
                  invalidCells += 1;
                }
              }
            }
          } else if (colPos < fList.length + rList.length) {
            const respIdx = colPos - fList.length;
            const parsed = parseNullableNumber(rawVal);
            if (parsed.ok) {
              row.responses[respIdx] = parsed.value;
              pastedCells += 1;
            } else {
              invalidCells += 1;
            }
          } else {
            row.note = String(rawVal || '').trim();
            pastedCells += 1;
          }
        }
      }
    });

    if (pastedCells > 0) {
      const warnSuffix =
        invalidCells > 0
          ? bi(` (${invalidCells} skipped)`, ` (ข้าม ${invalidCells} ช่อง)`)
          : '';
      ctx.toast?.(
        bi(
          `Pasted ${pastedCells} cell(s) across ${Math.min(matrix.length, (ctx.state?.design?.rows?.length || 0) - startRowIdx)} row(s)${warnSuffix}.`,
          `วางข้อมูล ${pastedCells} ช่องเรียบร้อยแล้ว${warnSuffix}`
        ),
        invalidCells > 0 ? 'warn' : 'good'
      );
    } else if (invalidCells > 0) {
      ctx.toast?.(
        bi('Pasted values did not match column data types.', 'ข้อมูลที่วางไม่ตรงกับชนิดข้อมูลของคอลัมน์'),
        'warn'
      );
    }
    return pastedCells;
  }

  function openPasteFallbackModal(startRowIdx = 0, startColPos = factors.length) {
    document.querySelectorAll('.luminadoe-paste-modal').forEach((el) => el.remove());
    const overlay = document.createElement('div');
    overlay.className = 'modal-overlay luminadoe-paste-modal';
    overlay.innerHTML = `
      <div class="glass-modal modal-dialog modal-sm">
        <div class="modal-header">
          <h3 class="modal-title">${escapeHtml(bi('Paste from Excel (TSV)', 'วางข้อมูลจาก Excel (TSV)'))}</h3>
          <button type="button" class="glass-btn glass-btn-ghost glass-btn-icon" data-close="true">✕</button>
        </div>
        <div class="modal-body">
          <div class="form-field mb-3">
            <label class="form-label">${escapeHtml(bi('Target Starting Column', 'คอลัมน์เริ่มต้นที่จะวาง'))}</label>
            <select class="glass-select" data-paste-col="true">
              ${editableCols
                .map((c, pos) => {
                  const label =
                    c.kind === 'factor'
                      ? `${factors[c.idx].id}: ${factors[c.idx].name}`
                      : c.kind === 'response'
                        ? `${responses[c.idx].id}: ${responses[c.idx].name}`
                        : t('sheet.note');
                  return `<option value="${pos}" ${pos === startColPos ? 'selected' : ''}>${escapeHtml(label)}</option>`;
                })
                .join('')}
            </select>
          </div>
          <div class="form-field">
            <label class="form-label">${escapeHtml(bi('Paste tab-separated cells below (Ctrl+V)', 'วางเซลล์จาก Excel ด้านล่าง (Ctrl+V)'))}</label>
            <textarea class="glass-textarea mono" rows="7" data-paste-box="true" placeholder="76.5&#10;78.0&#10;77.0"></textarea>
          </div>
        </div>
        <div class="modal-footer">
          <button type="button" class="glass-btn" data-close="true">${escapeHtml(t('common.cancel'))}</button>
          <button type="button" class="glass-btn-primary" data-apply-paste="true">${escapeHtml(t('common.apply'))}</button>
        </div>
      </div>
    `;
    const close = () => overlay.remove();
    overlay.addEventListener('click', (e) => {
      if (e.target === overlay) close();
    });
    overlay.querySelectorAll('[data-close]').forEach((b) => b.addEventListener('click', close));
    overlay.querySelector('[data-apply-paste]')?.addEventListener('click', () => {
      const txt = overlay.querySelector('[data-paste-box]')?.value || '';
      const colPos = Number(overlay.querySelector('[data-paste-col]')?.value ?? startColPos);
      close();
      applyTsvPaste(txt, startRowIdx, colPos);
    });
    document.body.appendChild(overlay);
    overlay.querySelector('[data-paste-box]')?.focus();
  }

  let exportMenuOpen = false;

  // Precompute invariant metadata once before assembling table rows
  const numFactors = factors.length;
  const numResponses = responses.length;
  const noteColPos = numFactors + numResponses;
  const ignoredTitleEsc = escapeHtml(t('sheet.ignored'));
  const deleteRowTitleEsc = escapeHtml(t('sheet.deleteRow'));
  const deleteDisabledAttr = rows.length <= 1 ? ' disabled' : '';

  const factorMeta = new Array(numFactors);
  for (let fIdx = 0; fIdx < numFactors; fIdx++) {
    const f = factors[fIdx];
    const numeric = isNumericFactor(f);
    let levels = null;
    if (!numeric) {
      const rawLevels = f.levels || [];
      levels = new Array(rawLevels.length);
      for (let li = 0; li < rawLevels.length; li++) {
        const rawStr = String(rawLevels[li]);
        levels[li] = { raw: rawStr, esc: escapeHtml(rawStr) };
      }
    }
    factorMeta[fIdx] = { numeric, levels };
  }

  const pointTypeCache = new Map();
  function getPointTypeInfo(pt) {
    let info = pointTypeCache.get(pt);
    if (!info) {
      info = {
        rowClass: pointTypeRowClass(pt),
        badgeClass: pointTypeBadgeClass(pt),
        labelEsc: escapeHtml(t(`sheet.pointType.${pt}`)),
      };
      pointTypeCache.set(pt, info);
    }
    return info;
  }

  // Flat array push + single join avoids deeply nested template allocations on 300-1,000+ rows
  const tbodyParts = [];
  for (let rIdx = 0; rIdx < rows.length; rIdx++) {
    const row = rows[rIdx];
    const pt = row.point_type || 'Custom';
    const ptInfo = getPointTypeInfo(pt);
    const trClass = ptInfo.rowClass
      ? row.ignored
        ? `${ptInfo.rowClass} row-ignored`
        : ptInfo.rowClass
      : row.ignored
        ? 'row-ignored'
        : '';

    tbodyParts.push(
      '<tr class="',
      trClass,
      '" data-row-idx="',
      rIdx,
      '"><td class="text-center cell-ignore-toggle"><input type="checkbox" data-toggle-ignore="',
      rIdx,
      row.ignored ? '" checked title="' : '" title="',
      ignoredTitleEsc,
      '" /></td><td class="num text-muted">',
      escapeHtml(row.std_order ?? rIdx + 1),
      '</td><td class="num">',
      escapeHtml(row.run_order ?? rIdx + 1),
      '</td><td class="cell-editable"><input type="number" min="1" step="1" class="cell-input num" style="min-width:48px;" data-block-input="',
      rIdx,
      '" value="',
      escapeHtml(row.block ?? 1),
      '" /></td><td><span class="glass-badge ',
      ptInfo.badgeClass,
      '">',
      ptInfo.labelEsc,
      '</span></td>'
    );

    const rowFactors = row.factors;
    for (let fIdx = 0; fIdx < numFactors; fIdx++) {
      const fm = factorMeta[fIdx];
      const val = rowFactors ? rowFactors[fIdx] : undefined;
      if (fm.numeric) {
        tbodyParts.push(
          '<td class="cell-editable"><input type="text" inputmode="decimal" class="cell-input num" data-grid-cell="true" data-row="',
          rIdx,
          '" data-col-pos="',
          fIdx,
          '" data-cell-kind="factor" data-field-idx="',
          fIdx,
          '" value="',
          formatCellNum(val),
          '" /></td>'
        );
      } else {
        const valStr = String(val);
        tbodyParts.push(
          '<td class="cell-editable"><select class="cell-select" data-grid-cell="true" data-row="',
          rIdx,
          '" data-col-pos="',
          fIdx,
          '" data-cell-kind="factor" data-field-idx="',
          fIdx,
          '">'
        );
        const lvls = fm.levels;
        for (let li = 0; li < lvls.length; li++) {
          const lv = lvls[li];
          tbodyParts.push(
            '<option value="',
            lv.esc,
            valStr === lv.raw ? '" selected>' : '">',
            lv.esc,
            '</option>'
          );
        }
        tbodyParts.push('</select></td>');
      }
    }

    const rowResponses = row.responses;
    for (let respIdx = 0; respIdx < numResponses; respIdx++) {
      const val = rowResponses ? rowResponses[respIdx] : null;
      tbodyParts.push(
        '<td class="cell-editable"><input type="text" inputmode="decimal" class="cell-input num" placeholder="—" data-grid-cell="true" data-row="',
        rIdx,
        '" data-col-pos="',
        numFactors + respIdx,
        '" data-cell-kind="response" data-field-idx="',
        respIdx,
        '" value="',
        formatCellNum(val),
        '" /></td>'
      );
    }

    tbodyParts.push(
      '<td class="cell-editable"><input type="text" class="cell-input" data-grid-cell="true" data-row="',
      rIdx,
      '" data-col-pos="',
      noteColPos,
      '" data-cell-kind="note" data-field-idx="0" value="',
      row.note ? escapeHtml(row.note) : '',
      '" placeholder="" /></td><td class="text-center"><button type="button" class="glass-btn glass-btn-ghost glass-btn-sm glass-btn-icon" data-delete-row="',
      rIdx,
      '"',
      deleteDisabledAttr,
      ' title="',
      deleteRowTitleEsc,
      '">✕</button></td></tr>'
    );
  }
  const tbodyHtml = tbodyParts.join('');

  container.innerHTML = `
    <div class="stage-content">
      <div class="view-header">
        <div>
          <div class="flex items-center gap-2 flex-wrap">
            <h1 class="view-title">${escapeHtml(t('sheet.title'))}</h1>
            <span class="glass-badge badge-primary">${escapeHtml(design.name || '')}</span>
          </div>
          <p class="view-subtitle">${escapeHtml(t('sheet.subtitle'))}</p>
        </div>
        <div class="view-actions">
          <span class="glass-badge badge-good" data-sheet-active-pill>
            ${escapeHtml(t('sheet.activeRuns', { active: activeCount, total: rows.length }))}
          </span>
          <span class="glass-badge ${ignoredCount > 0 ? 'badge-warn' : 'badge-neutral'}" data-sheet-ignored-pill>
            ${escapeHtml(t('sheet.ignoredRuns', { count: ignoredCount }))}
          </span>
        </div>
      </div>

      <!-- Main Spreadsheet Scientific Surface -->
      <div class="scientific-surface">
        <!-- Action Toolbar -->
        <div class="table-toolbar">
          <div class="flex items-center gap-2 flex-wrap">
            <div class="glass-segmented" role="group" aria-label="Sort order">
              <button type="button" class="glass-segmented-btn ${isSortedByStd ? 'active' : ''}" data-action="sort-std">
                ${escapeHtml(t('sheet.sortByStd'))}
              </button>
              <button type="button" class="glass-segmented-btn ${isSortedByRun ? 'active' : ''}" data-action="sort-run">
                ${escapeHtml(t('sheet.sortByRun'))}
              </button>
            </div>

            <button type="button" class="glass-btn glass-btn-sm glass-btn-success" data-action="add-row">
              ${escapeHtml(t('sheet.addRow'))}
            </button>

            <button
              type="button"
              class="glass-btn glass-btn-sm glass-btn-primary"
              data-action="augment-design"
              title="${escapeHtml(t('sheet.augmentDesc'))}"
            >
              <span>🧬</span>
              <span>${escapeHtml(t('sheet.augment'))}</span>
            </button>

            <button type="button" class="glass-btn glass-btn-sm" data-action="undo" ${undoStack.length ? '' : 'disabled'} title="Ctrl+Z">
              <span>↩</span>
              <span>${escapeHtml(bi('Undo', 'เลิกทำ'))}</span>
              <span class="text-xs text-muted" data-undo-count>${undoStack.length ? `(${undoStack.length})` : ''}</span>
            </button>

            <button type="button" class="glass-btn glass-btn-sm" data-action="redo" ${redoStack.length ? '' : 'disabled'} title="Ctrl+Y">
              <span>↪</span>
              <span>${escapeHtml(bi('Redo', 'ทำซ้ำ'))}</span>
            </button>
          </div>

          <div class="flex items-center gap-2 flex-wrap">
            <button type="button" class="glass-btn glass-btn-sm" data-action="paste-excel" title="Ctrl+V">
              <span>📋</span>
              <span>${escapeHtml(bi('Paste from Excel (Ctrl+V)', 'วางจาก Excel (Ctrl+V)'))}</span>
            </button>

            <button type="button" class="glass-btn glass-btn-sm" data-action="copy-tsv">
              <span>📄</span>
              <span>${escapeHtml(bi('Copy Table (TSV)', 'คัดลอกตาราง (TSV)'))}</span>
            </button>

            <button type="button" class="glass-btn glass-btn-sm" data-action="import-file">
              <span>📥</span>
              <span>${escapeHtml(bi('Import (.doex/.csv/.xlsx/.dxpx)', 'นำเข้าไฟล์'))}</span>
            </button>

            <div style="position:relative;">
              <button type="button" class="glass-btn glass-btn-sm" data-action="toggle-export">
                <span>📤</span>
                <span>${escapeHtml(t('ribbon.export'))} ▾</span>
              </button>
              <div
                class="glass-popover"
                data-export-menu="true"
                style="display:none;position:absolute;right:0;top:calc(100% + 6px);min-width:210px;padding:6px;z-index:var(--z-popover);flex-direction:column;gap:3px;"
              >
                <button type="button" class="glass-nav-item" data-export="doex">💾 ${escapeHtml(t('ribbon.exportDoex'))}</button>
                <button type="button" class="glass-nav-item" data-export="csv">📊 ${escapeHtml(t('ribbon.exportCsv'))}</button>
                <button type="button" class="glass-nav-item" data-export="xlsx">📗 ${escapeHtml(t('ribbon.exportXlsx'))}</button>
                <button type="button" class="glass-nav-item" data-export="docx">📘 ${escapeHtml(t('ribbon.exportDocx'))}</button>
                <button type="button" class="glass-nav-item" data-export="html">🖨️ ${escapeHtml(t('ribbon.exportHtml'))}</button>
              </div>
            </div>
          </div>
        </div>

        <!-- Interactive Spreadsheet Grid -->
        <div class="doe-grid-wrap">
          <table class="doe-grid" data-doe-grid="true">
            <thead>
              <tr>
                <th class="col-meta text-center" style="width:54px;">${escapeHtml(t('sheet.ignored'))}</th>
                <th class="col-meta num" style="width:54px;">${escapeHtml(t('sheet.stdOrder'))}</th>
                <th class="col-meta num" style="width:54px;">${escapeHtml(t('sheet.runOrder'))}</th>
                <th class="col-meta num" style="width:66px;">${escapeHtml(t('sheet.block'))}</th>
                <th class="col-meta" style="width:102px;">${escapeHtml(t('sheet.pointType'))}</th>
                ${factors
                  .map((f) => {
                    const sub = isNumericFactor(f)
                      ? `${f.units ? `${f.units} · ` : ''}[${formatNum(f.low, 3, { trimZeros: true })}, ${formatNum(f.high, 3, { trimZeros: true })}]`
                      : `${f.units ? `${f.units} · ` : ''}${(f.levels || []).length} ${bi('lvls', 'ระดับ')}`;
                    return `
                      <th class="col-factor ${isNumericFactor(f) ? 'num' : ''}">
                        <div><span class="mono">${escapeHtml(f.id)}:</span> ${escapeHtml(f.name)}</div>
                        <span class="col-sub">${escapeHtml(sub)}</span>
                      </th>
                    `;
                  })
                  .join('')}
                ${responses
                  .map(
                    (r) => `
                      <th class="col-response num">
                        <div><span class="mono">${escapeHtml(r.id)}:</span> ${escapeHtml(r.name)}</div>
                        <span class="col-sub">${escapeHtml(r.units || bi('Response', 'ผลตอบสนอง'))}</span>
                      </th>
                    `
                  )
                  .join('')}
                <th class="col-meta" style="min-width:130px;">${escapeHtml(t('sheet.note'))}</th>
                <th class="col-meta text-center" style="width:46px;"></th>
              </tr>
            </thead>
            <tbody>${tbodyHtml}</tbody>
          </table>
        </div>

        <!-- Bottom Hint Footer -->
        <div class="chart-footer">
          <span>💡 ${escapeHtml(t('sheet.pasteHint'))}</span>
          <span class="text-xs">
            ${escapeHtml(
              bi(
                'Excel tip: Focus any cell and press Ctrl+V to paste multi-row/multi-column TSV blocks directly.',
                'เคล็ดลับ Excel: คลิกเซลล์เริ่มต้นแล้วกด Ctrl+V เพื่อวางข้อมูลหลายแถว/คอลัมน์จาก Excel ได้ทันที'
              )
            )}
          </span>
        </div>
      </div>
    </div>
  `;

  // Track last focused grid cell for Paste button convenience
  let lastFocusedCell = { row: 0, colPos: factors.length };

  gridTable = container.querySelector('[data-doe-grid="true"]');
  actEl = container.querySelector('[data-sheet-active-pill]');
  ignEl = container.querySelector('[data-sheet-ignored-pill]');
  undoBtn = container.querySelector('[data-action="undo"]');
  undoBadge = undoBtn ? undoBtn.querySelector('[data-undo-count]') : null;
  redoBtn = container.querySelector('[data-action="redo"]');

  // Toolbar Actions
  container.querySelector('[data-action="sort-std"]')?.addEventListener('click', () => {
    commitStructuralEdit((d) => {
      d.rows.sort((a, b) => (a.std_order ?? 0) - (b.std_order ?? 0));
    });
  });

  container.querySelector('[data-action="sort-run"]')?.addEventListener('click', () => {
    commitStructuralEdit((d) => {
      d.rows.sort((a, b) => (a.run_order ?? 0) - (b.run_order ?? 0));
    });
  });

  container.querySelector('[data-action="add-row"]')?.addEventListener('click', () => {
    commitStructuralEdit((d) => {
      const maxStd = d.rows.reduce((m, r) => Math.max(m, r.std_order || 0), 0);
      const maxRun = d.rows.reduce((m, r) => Math.max(m, r.run_order || 0), 0);
      d.rows.push({
        std_order: maxStd + 1,
        run_order: maxRun + 1,
        block: 1,
        point_type: 'Custom',
        factors: (d.factors || []).map((f) =>
          isNumericFactor(f) ? 0.5 * (f.low + f.high) : f.levels?.[0] || ''
        ),
        responses: (d.responses || []).map(() => null),
        ignored: false,
        note: '',
      });
    });
    ctx.toast?.(bi('Added new custom run row.', 'เพิ่มแถวการทดลองใหม่แล้ว'), 'good');
  });

  container.querySelector('[data-action="augment-design"]')?.addEventListener('click', () => {
    openAugmentModal(ctx, {
      onApply(augmented) {
        commitStructuralEdit((d) => {
          d.kind = augmented.kind;
          d.rows = augmented.rows;
          d.notes = augmented.notes;
        });
      },
    });
  });

  undoBtn?.addEventListener('click', applyUndo);
  redoBtn?.addEventListener('click', applyRedo);

  container.querySelector('[data-action="copy-tsv"]')?.addEventListener('click', async () => {
    try {
      await copyText(buildDesignTsv());
      ctx.toast?.(t('anova.copied'), 'good');
    } catch (err) {
      ctx.toast?.(err?.message || String(err), 'error');
    }
  });

  container.querySelector('[data-action="paste-excel"]')?.addEventListener('click', async () => {
    if (navigator.clipboard && typeof navigator.clipboard.readText === 'function') {
      try {
        const text = await navigator.clipboard.readText();
        if (text && text.trim()) {
          applyTsvPaste(text, lastFocusedCell.row, lastFocusedCell.colPos);
          return;
        }
      } catch {
        // Browser permission blocked -> open fallback modal
      }
    }
    openPasteFallbackModal(lastFocusedCell.row, lastFocusedCell.colPos);
  });

  container.querySelector('[data-action="import-file"]')?.addEventListener('click', () => {
    openImportModal(ctx);
  });

  // Export dropdown toggle & outside-click close
  const exportMenu = container.querySelector('[data-export-menu="true"]');
  const exportToggleBtn = container.querySelector('[data-action="toggle-export"]');
  const closeExportMenu = () => {
    exportMenuOpen = false;
    if (exportMenu) exportMenu.style.display = 'none';
  };
  exportToggleBtn?.addEventListener('click', (e) => {
    e.stopPropagation();
    exportMenuOpen = !exportMenuOpen;
    if (exportMenu) exportMenu.style.display = exportMenuOpen ? 'flex' : 'none';
  });
  container.querySelectorAll('[data-export]').forEach((btn) => {
    btn.addEventListener('click', () => {
      const fmt = btn.getAttribute('data-export');
      closeExportMenu();
      performExport(fmt, ctx);
    });
  });
  const onDocClick = (e) => {
    if (exportMenuOpen && exportMenu && !exportMenu.contains(e.target) && e.target !== exportToggleBtn) {
      closeExportMenu();
    }
  };
  document.addEventListener('click', onDocClick);

  // Keyboard shortcut Ctrl+Z / Ctrl+Y for sheet undo/redo when not actively typing inside an input
  const onWindowKeyDown = (e) => {
    if (!container.isConnected) return;
    const tag = document.activeElement?.tagName;
    if (tag === 'INPUT' || tag === 'TEXTAREA') return;
    if ((e.ctrlKey || e.metaKey) && !e.shiftKey && e.key.toLowerCase() === 'z') {
      if (undoStack.length > 0) {
        e.preventDefault();
        applyUndo();
      }
    } else if (
      (e.ctrlKey || e.metaKey) &&
      (e.key.toLowerCase() === 'y' || (e.shiftKey && e.key.toLowerCase() === 'z'))
    ) {
      if (redoStack.length > 0) {
        e.preventDefault();
        applyRedo();
      }
    }
  };
  window.addEventListener('keydown', onWindowKeyDown);

  // =========================================================================
  // O(1) Event Delegation on gridTable (5 listeners total regardless of rows)
  // =========================================================================

  // 1. Track last focused grid cell for Paste button convenience
  const onGridFocusIn = (e) => {
    const cell = e.target?.closest?.('[data-grid-cell="true"]');
    if (!cell || !gridTable.contains(cell)) return;
    lastFocusedCell = {
      row: Number(cell.getAttribute('data-row')) || 0,
      colPos: Number(cell.getAttribute('data-col-pos')) || 0,
    };
  };

  // 2. Dispatch scalar cell edits (ignore toggle, block integer, factor/response/note cells)
  const onGridChange = (e) => {
    const target = e.target;
    if (!(target instanceof Element) || !gridTable.contains(target)) return;

    // Ignore checkbox toggle
    if (target.hasAttribute('data-toggle-ignore')) {
      const rIdx = Number(target.getAttribute('data-toggle-ignore'));
      const checked = Boolean(target.checked);
      const tr = target.closest('tr');
      if (tr) tr.classList.toggle('row-ignored', checked);
      const prev = Boolean(ctx.state?.design?.rows?.[rIdx]?.ignored);
      commitCellEdit({
        rowIdx: rIdx,
        target: 'ignored',
        fieldIdx: 0,
        prev,
        next: checked,
      });
      return;
    }

    // Block integer edit
    if (target.hasAttribute('data-block-input')) {
      const rIdx = Number(target.getAttribute('data-block-input'));
      const val = Math.max(1, Math.round(Number(target.value) || 1));
      target.value = String(val);
      const prev = ctx.state?.design?.rows?.[rIdx]?.block ?? 1;
      commitCellEdit({
        rowIdx: rIdx,
        target: 'block',
        fieldIdx: 0,
        prev,
        next: val,
      });
      return;
    }

    // Editable grid cells (factor / response / note)
    if (target.getAttribute('data-grid-cell') !== 'true') return;
    const rIdx = Number(target.getAttribute('data-row'));
    const cellKind = target.getAttribute('data-cell-kind');
    const fieldIdx = Number(target.getAttribute('data-field-idx'));
    const raw = target.value;
    const curRow = ctx.state?.design?.rows?.[rIdx];
    if (!curRow) return;

    if (cellKind === 'factor') {
      const fDef = ctx.state?.design?.factors?.[fieldIdx];
      if (!fDef) return;
      if (isNumericFactor(fDef)) {
        const parsed = parseNullableNumber(raw);
        if (!parsed.ok || parsed.value === null) {
          ctx.toast?.(bi('Factor value must be numeric.', 'ค่าปัจจัยต้องเป็นตัวเลข'), 'error');
          target.value = formatCellNum(curRow.factors?.[fieldIdx]);
          return;
        }
        const prev = curRow.factors?.[fieldIdx];
        commitCellEdit({
          rowIdx: rIdx,
          target: 'factor',
          fieldIdx,
          prev,
          next: parsed.value,
        });
      } else {
        const prev = curRow.factors?.[fieldIdx] ?? '';
        commitCellEdit({
          rowIdx: rIdx,
          target: 'factor',
          fieldIdx,
          prev,
          next: raw,
        });
      }
    } else if (cellKind === 'response') {
      const parsed = parseNullableNumber(raw);
      if (!parsed.ok) {
        ctx.toast?.(
          bi('Response must be a finite number or blank.', 'ค่าผลตอบสนองต้องเป็นตัวเลขหรือปล่อยว่าง'),
          'error'
        );
        target.value = formatCellNum(curRow.responses?.[fieldIdx]);
        return;
      }
      const prev = curRow.responses?.[fieldIdx] ?? null;
      commitCellEdit({
        rowIdx: rIdx,
        target: 'response',
        fieldIdx,
        prev,
        next: parsed.value,
      });
    } else if (cellKind === 'note') {
      const prev = curRow.note ?? '';
      commitCellEdit({
        rowIdx: rIdx,
        target: 'note',
        fieldIdx: 0,
        prev,
        next: raw,
      });
    }
  };

  // 3. Delete row button clicks
  const onGridClick = (e) => {
    const btn = e.target?.closest?.('[data-delete-row]');
    if (!btn || !gridTable.contains(btn) || btn.disabled) return;
    const rIdx = Number(btn.getAttribute('data-delete-row'));
    if ((ctx.state?.design?.rows?.length || 0) <= 1) return;
    commitStructuralEdit((d) => {
      d.rows.splice(rIdx, 1);
    });
  };

  // 4. Spreadsheet-style Enter / ArrowDown / ArrowUp vertical navigation (O(1) row lookup)
  const onGridKeyDown = (e) => {
    if (e.key !== 'Enter' && e.key !== 'ArrowDown' && e.key !== 'ArrowUp') return;
    const cell = e.target?.closest?.('[data-grid-cell="true"]');
    if (!cell || !gridTable.contains(cell) || cell.tagName === 'SELECT') return;
    const rIdx = Number(cell.getAttribute('data-row'));
    const colPos = Number(cell.getAttribute('data-col-pos'));
    const targetRow = rIdx + (e.key === 'ArrowUp' ? -1 : 1);
    if (targetRow < 0) return;

    const targetTr = gridTable.tBodies?.[0]?.rows?.[targetRow];
    const nextInput =
      targetTr && Number(targetTr.getAttribute('data-row-idx')) === targetRow
        ? targetTr.querySelector(`[data-grid-cell="true"][data-col-pos="${colPos}"]`)
        : gridTable.querySelector(
            `[data-grid-cell="true"][data-row="${targetRow}"][data-col-pos="${colPos}"]`
          );
    if (nextInput) {
      e.preventDefault();
      nextInput.focus();
      if (typeof nextInput.select === 'function') nextInput.select();
    }
  };

  // 5. Live multi-cell Excel TSV paste directly inside the grid!
  const onGridPaste = (e) => {
    const target = e.target?.closest?.('[data-grid-cell="true"]');
    if (!target) return;
    const text = e.clipboardData?.getData('text/plain') || '';
    if (!text) return;

    // Intercept if multi-column (\t) or multi-row (\n); single scalar falls through to native input paste
    const isMultiCell = text.includes('\t') || text.trim().includes('\n') || text.trim().includes('\r');
    if (!isMultiCell) return;

    e.preventDefault();
    const startRow = Number(target.getAttribute('data-row')) || 0;
    const startCol = Number(target.getAttribute('data-col-pos')) || 0;
    applyTsvPaste(text, startRow, startCol);
  };

  if (gridTable) {
    gridTable.addEventListener('focusin', onGridFocusIn);
    gridTable.addEventListener('change', onGridChange);
    gridTable.addEventListener('click', onGridClick);
    gridTable.addEventListener('keydown', onGridKeyDown);
    gridTable.addEventListener('paste', onGridPaste);
  }

  const teardown = () => {
    document.removeEventListener('click', onDocClick);
    window.removeEventListener('keydown', onWindowKeyDown);
    if (gridTable) {
      gridTable.removeEventListener('focusin', onGridFocusIn);
      gridTable.removeEventListener('change', onGridChange);
      gridTable.removeEventListener('click', onGridClick);
      gridTable.removeEventListener('keydown', onGridKeyDown);
      gridTable.removeEventListener('paste', onGridPaste);
    }
  };
  containerSheetCleanup.set(container, teardown);

  return () => {
    const activeTeardown = containerSheetCleanup.get(container);
    if (typeof activeTeardown === 'function') {
      containerSheetCleanup.delete(container);
      activeTeardown();
    }
  };
}

/* ==========================================================================
   3. renderNotes(container, ctx) — Study Notes & Experiment Log
   ========================================================================== */

export function renderNotes(container, ctx) {
  const design = ctx.state?.design;
  if (!design) {
    renderEmptyDesignState(container, ctx);
    return () => {};
  }

  containerRenderGen.set(container, (containerRenderGen.get(container) || 0) + 1);

  const factors = design.factors || [];
  const responses = design.responses || [];
  const rows = design.rows || [];
  const activeCount = rows.filter((r) => !r.ignored).length;

  container.innerHTML = `
    <div class="stage-content">
      <div class="view-header">
        <div>
          <h1 class="view-title">${escapeHtml(t('notes.title'))}</h1>
          <p class="view-subtitle">${escapeHtml(t('notes.subtitle'))}</p>
        </div>
        <div class="view-actions">
          <button type="button" class="glass-btn glass-btn-sm" data-action="insert-ts">
            <span>🕒</span>
            <span>${escapeHtml(bi('+ Insert Timestamp', '+ แทรกเวลาปัจจุบัน'))}</span>
          </button>
          <button type="button" class="glass-btn glass-btn-sm" data-action="insert-meta">
            <span>📋</span>
            <span>${escapeHtml(bi('+ Insert Study Snapshot', '+ แทรกสรุปแผนการทดลอง'))}</span>
          </button>
          <button type="button" class="glass-btn glass-btn-sm" data-action="copy-notes">
            <span>📄</span>
            <span>${escapeHtml(bi('Copy Notes', 'คัดลอกบันทึก'))}</span>
          </button>
        </div>
      </div>

      <div class="split-pane">
        <!-- Study Metadata Quick Card -->
        <div class="scientific-surface">
          <div class="scientific-surface-header">
            <h3 class="scientific-surface-title">${escapeHtml(t('notes.designSummary'))}</h3>
            <span class="glass-badge badge-primary">${escapeHtml(formatDesignKind(design.kind))}</span>
          </div>
          <div class="scientific-surface-body flex-col gap-3">
            <div>
              <div class="form-label">${escapeHtml(t('wizard.designName'))}</div>
              <div style="font-weight:700;margin-top:2px;">${escapeHtml(design.name)}</div>
            </div>
            <div class="flex gap-2 flex-wrap">
              <span class="glass-badge badge-good">${escapeHtml(t('sheet.activeRuns', { active: activeCount, total: rows.length }))}</span>
              <span class="glass-badge badge-primary">${escapeHtml(t('app.factorsCount', { count: factors.length }))}</span>
              <span class="glass-badge badge-violet">${escapeHtml(t('app.responsesCount', { count: responses.length }))}</span>
            </div>

            <div>
              <div class="form-label mb-2">${escapeHtml(t('notes.factorSummary'))}</div>
              <div class="flex-col gap-1 text-xs">
                ${factors
                  .map((f) => {
                    const range = isNumericFactor(f)
                      ? `[${formatNum(f.low, 3, { trimZeros: true })}, ${formatNum(f.high, 3, { trimZeros: true })}]`
                      : `{${(f.levels || []).join(', ')}}`;
                    return `<div class="flex justify-between gap-2"><span><strong>${escapeHtml(f.id)}</strong>: ${escapeHtml(f.name)}${f.units ? ` (${escapeHtml(f.units)})` : ''}</span><span class="mono text-muted">${escapeHtml(range)}</span></div>`;
                  })
                  .join('')}
              </div>
            </div>

            <div>
              <div class="form-label mb-2">${escapeHtml(t('notes.responseSummary'))}</div>
              <div class="flex-col gap-1 text-xs">
                ${responses
                  .map(
                    (r) =>
                      `<div class="flex justify-between gap-2"><span><strong>${escapeHtml(r.id)}</strong>: ${escapeHtml(r.name)}</span><span class="text-muted">${escapeHtml(r.units || '—')}</span></div>`
                  )
                  .join('')}
              </div>
            </div>
          </div>
        </div>

        <!-- Notes & Experiment Log Editor -->
        <div class="glass-panel p-4 flex-col gap-3">
          <div class="flex items-center justify-between gap-2">
            <label class="form-label" for="luminadoe-notes-editor">
              ${escapeHtml(bi('Experiment Log & Protocol Notes', 'บันทึกการทดลองและข้อสังเกต'))}
            </label>
            <span class="text-xs text-muted mono" data-notes-counter>
              ${(design.notes || '').length} ${escapeHtml(bi('chars', 'ตัวอักษร'))}
            </span>
          </div>
          <textarea
            id="luminadoe-notes-editor"
            class="glass-textarea"
            style="min-height:360px;line-height:1.65;font-family:var(--font-sans);"
            placeholder="${escapeHtml(t('notes.placeholder'))}"
          >${escapeHtml(design.notes || '')}</textarea>
          <div class="flex items-center justify-between text-xs text-muted">
            <span>${escapeHtml(bi('Changes are saved automatically to the active project (.doex).', 'บันทึกการเปลี่ยนแปลงอัตโนมัติในโปรเจกต์ปัจจุบัน (.doex)'))}</span>
            <span class="glass-badge badge-good" data-notes-saved style="opacity:0;transition:opacity 200ms;">
              ✓ ${escapeHtml(bi('Saved', 'บันทึกแล้ว'))}
            </span>
          </div>
        </div>
      </div>
    </div>
  `;

  const textarea = container.querySelector('#luminadoe-notes-editor');
  const counterEl = container.querySelector('[data-notes-counter]');
  const savedBadge = container.querySelector('[data-notes-saved]');
  let savedTimer = null;

  function syncNotesValue(nextText) {
    if (counterEl) {
      counterEl.textContent = `${nextText.length} ${bi('chars', 'ตัวอักษร')}`;
    }
    const nextGen = (containerRenderGen.get(container) || 0) + 1;
    containerRenderGen.set(container, nextGen);
    ctx.updateDesign?.((d) => {
      d.notes = nextText;
    });
    if (savedBadge) {
      savedBadge.style.opacity = '1';
      clearTimeout(savedTimer);
      savedTimer = setTimeout(() => {
        if (savedBadge.isConnected) savedBadge.style.opacity = '0';
      }, 1600);
    }
  }

  function insertAtCursor(snippet) {
    if (!textarea) return;
    const start = textarea.selectionStart ?? textarea.value.length;
    const end = textarea.selectionEnd ?? textarea.value.length;
    const before = textarea.value.slice(0, start);
    const after = textarea.value.slice(end);
    const prefix = before.length > 0 && !before.endsWith('\n') ? '\n' : '';
    const inserted = `${prefix}${snippet}`;
    textarea.value = before + inserted + after;
    const nextPos = start + inserted.length;
    textarea.focus();
    textarea.setSelectionRange(nextPos, nextPos);
    syncNotesValue(textarea.value);
  }

  textarea?.addEventListener('input', (e) => {
    syncNotesValue(e.target.value);
  });

  container.querySelector('[data-action="insert-ts"]')?.addEventListener('click', () => {
    const now = new Date();
    const pad = (n) => String(n).padStart(2, '0');
    const stamp = `[${now.getFullYear()}-${pad(now.getMonth() + 1)}-${pad(now.getDate())} ${pad(
      now.getHours()
    )}:${pad(now.getMinutes())}] `;
    insertAtCursor(stamp);
  });

  container.querySelector('[data-action="insert-meta"]')?.addEventListener('click', () => {
    const d = ctx.state?.design;
    if (!d) return;
    const act = (d.rows || []).filter((r) => !r.ignored).length;
    const fStr = (d.factors || [])
      .map((f) =>
        isNumericFactor(f)
          ? `${f.id}=${f.name} [${f.low}, ${f.high}]${f.units ? ` ${f.units}` : ''}`
          : `${f.id}=${f.name} {${(f.levels || []).join('/')}}`
      )
      .join('; ');
    const rStr = (d.responses || [])
      .map((r) => `${r.id}=${r.name}${r.units ? ` (${r.units})` : ''}`)
      .join('; ');
    const snap = `--- Study Snapshot (${d.name}) ---\nDesign: ${d.kind} | Runs: ${act}/${d.rows.length} active | Blocks: ${getDistinctBlockCount(d.rows)}\nFactors: ${fStr}\nResponses: ${rStr}\n`;
    insertAtCursor(snap);
  });

  container.querySelector('[data-action="copy-notes"]')?.addEventListener('click', async () => {
    try {
      await copyText(textarea?.value || '');
      ctx.toast?.(t('anova.copied'), 'good');
    } catch (err) {
      ctx.toast?.(err?.message || String(err), 'error');
    }
  });

  return () => {
    clearTimeout(savedTimer);
  };
}

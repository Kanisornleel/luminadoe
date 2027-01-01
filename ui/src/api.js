/**
 * LuminaDOE — Unified Tauri v2 / Pure-Rust HTTP Bridge Transport Adapter
 * Zero dependencies, ES2022.
 *
 * Automatically detects:
 *   1. Native Tauri v2 (`window.__TAURI__?.core?.invoke`) -> calls
 *      `doe_invoke({ cmd, payloadJson: JSON.stringify(payload) })`
 *      (with fallback to direct named command `invoke(cmd, { payloadJson })`).
 *   2. Pure-Rust `doe_bridge` HTTP server -> `POST /api/<cmd>` with JSON body.
 *
 * Parses the uniform `{ ok: true, data }` / `{ ok: false, error }` envelope
 * defined in `docs/API_CONTRACT.md` and exposes typed helper wrappers plus
 * browser download & Word/Excel clipboard helpers.
 */

let apiBaseUrl =
  (typeof window !== 'undefined' && typeof window.__LUMINADOE_API_BASE__ === 'string'
    ? window.__LUMINADOE_API_BASE__
    : ''
  ).replace(/\/+$/, '');

export class DoeApiError extends Error {
  constructor(message, command = '', status = null, details = null) {
    super(message);
    this.name = 'DoeApiError';
    this.command = command;
    this.status = status;
    this.details = details;
  }
}

function createAbortError(message = 'Aborted') {
  const err = new Error(message);
  err.name = 'AbortError';
  return err;
}

export function isAbortError(err) {
  return Boolean(err && err.name === 'AbortError');
}

/**
 * Ensures at most 1 in-flight async task at a time and coalesces rapid calls
 * while busy into a single latest pending execution.
 *
 * When a newer call arrives while a previous task is in-flight, the previous
 * AbortController is aborted immediately and `AbortError` rejections are
 * suppressed cleanly. Call `.cancel()` during view teardown to abort any
 * active request and discard queued work.
 */
export function createLatestRunner(taskFn) {
  if (typeof taskFn !== 'function') {
    throw new TypeError('createLatestRunner requires a task function');
  }

  let inFlight = false;
  let activeController = null;
  let hasPending = false;
  let pendingArgs;
  let drainPromise = null;

  async function drain() {
    inFlight = true;
    let lastResult;
    try {
      while (hasPending) {
        const args = pendingArgs;
        hasPending = false;
        pendingArgs = undefined;

        const controller = new AbortController();
        activeController = controller;

        try {
          lastResult = await taskFn(args, controller.signal);
        } catch (err) {
          if (!isAbortError(err) && !controller.signal.aborted) {
            throw err;
          }
        } finally {
          if (activeController === controller) {
            activeController = null;
          }
        }
      }
      return lastResult;
    } finally {
      inFlight = false;
      activeController = null;
      drainPromise = null;
      if (hasPending) {
        drainPromise = drain();
      }
    }
  }

  function run(args) {
    pendingArgs = args;
    hasPending = true;

    if (inFlight) {
      if (activeController && !activeController.signal.aborted) {
        activeController.abort();
      }
      return drainPromise;
    }

    drainPromise = drain();
    return drainPromise;
  }

  function cancel() {
    hasPending = false;
    pendingArgs = undefined;
    if (activeController && !activeController.signal.aborted) {
      activeController.abort();
    }
  }

  run.run = run;
  run.cancel = cancel;
  Object.defineProperty(run, 'isRunning', {
    get() {
      return inFlight;
    },
  });

  return run;
}

const loadedSampleObjects = new WeakSet();

export function isLoadedSample(obj) {
  return Boolean(obj && typeof obj === 'object' && loadedSampleObjects.has(obj));
}

export function isTauri() {
  return (
    typeof window !== 'undefined' &&
    Boolean(window.__TAURI__ && window.__TAURI__.core && typeof window.__TAURI__.core.invoke === 'function')
  );
}

export function getTransportMode() {
  return isTauri() ? 'tauri' : 'bridge';
}

export function setApiBase(url) {
  apiBaseUrl = String(url || '').replace(/\/+$/, '');
}

export function getApiBase() {
  return apiBaseUrl;
}

function parseEnvelope(raw, cmd) {
  let parsed = raw;
  if (typeof raw === 'string') {
    try {
      parsed = JSON.parse(raw);
    } catch (err) {
      throw new DoeApiError(
        `Invalid JSON response from "${cmd}": ${err.message}`,
        cmd,
        null,
        raw
      );
    }
  }

  if (!parsed || typeof parsed !== 'object') {
    throw new DoeApiError(`Empty or malformed response from "${cmd}"`, cmd, null, parsed);
  }

  if (parsed.ok === false) {
    throw new DoeApiError(
      parsed.error || `Command "${cmd}" failed`,
      cmd,
      null,
      parsed
    );
  }

  if (Object.prototype.hasOwnProperty.call(parsed, 'data')) {
    return parsed.data;
  }

  // Fallback if a command ever returned raw payload without envelope
  return parsed;
}

/**
 * Invokes any LuminaDOE backend command uniformly across Tauri v2 IPC and
 * the pure-Rust HTTP `doe_bridge` server.
 * Supports optional `{ signal }` AbortSignal cancellation.
 */
export async function invoke(cmd, payload = {}, options = {}) {
  const signal = options && typeof options === 'object' ? options.signal : undefined;
  if (signal?.aborted) {
    throw createAbortError();
  }

  const safePayload = payload === undefined || payload === null ? {} : payload;
  const payloadJson = JSON.stringify(safePayload);

  if (isTauri()) {
    const tauriInvoke = window.__TAURI__.core.invoke;
    let raw;
    try {
      raw = await tauriInvoke('doe_invoke', { cmd, payloadJson });
    } catch (primaryErr) {
      if (signal?.aborted) {
        throw createAbortError();
      }
      const msg = String(primaryErr && primaryErr.message ? primaryErr.message : primaryErr);
      // Graceful fallback if a Tauri build registers named commands instead of doe_invoke
      if (/unknown command|not found/i.test(msg)) {
        try {
          raw = await tauriInvoke(cmd, { payloadJson });
        } catch (fallbackErr) {
          if (signal?.aborted) {
            throw createAbortError();
          }
          throw new DoeApiError(
            String(fallbackErr && fallbackErr.message ? fallbackErr.message : fallbackErr),
            cmd,
            null,
            fallbackErr
          );
        }
      } else {
        throw new DoeApiError(msg, cmd, null, primaryErr);
      }
    }
    if (signal?.aborted) {
      throw createAbortError();
    }
    return parseEnvelope(raw, cmd);
  }

  // Pure-Rust HTTP bridge mode
  const url = `${apiBaseUrl}/api/${encodeURIComponent(cmd)}`;
  let res;
  try {
    res = await fetch(url, {
      method: 'POST',
      headers: {
        'Content-Type': 'application/json',
        Accept: 'application/json',
      },
      body: payloadJson,
      signal,
    });
  } catch (netErr) {
    if (isAbortError(netErr) || signal?.aborted) {
      throw createAbortError(netErr?.message || 'Aborted');
    }
    throw new DoeApiError(
      `Unable to reach LuminaDOE engine (${url}): ${netErr.message || netErr}`,
      cmd,
      0,
      netErr
    );
  }

  let text;
  try {
    text = await res.text();
  } catch (readErr) {
    if (isAbortError(readErr) || signal?.aborted) {
      throw createAbortError(readErr?.message || 'Aborted');
    }
    throw new DoeApiError(
      `Failed reading response from "${cmd}": ${readErr.message || readErr}`,
      cmd,
      res.status,
      readErr
    );
  }

  if (signal?.aborted) {
    throw createAbortError();
  }

  if (!res.ok) {
    // Try extracting structured { ok: false, error } even on 4xx/5xx responses
    try {
      const errObj = JSON.parse(text);
      if (errObj && typeof errObj.error === 'string') {
        throw new DoeApiError(errObj.error, cmd, res.status, errObj);
      }
    } catch (e) {
      if (e instanceof DoeApiError) throw e;
    }
    throw new DoeApiError(
      `Engine HTTP ${res.status} on "${cmd}": ${text.slice(0, 240) || res.statusText}`,
      cmd,
      res.status,
      text
    );
  }

  return parseEnvelope(text, cmd);
}

/**
 * Typed convenience API wrappers matching every command in docs/API_CONTRACT.md.
 */
export const api = {
  // 23. Health check
  health() {
    return invoke('health', {});
  },

  // 1-2. Built-in benchmark samples
  listSamples() {
    return invoke('list_samples', {});
  },

  async loadSample(sampleIdOrPayload) {
    const payload =
      typeof sampleIdOrPayload === 'string'
        ? { sample_id: sampleIdOrPayload }
        : sampleIdOrPayload;
    const res = await invoke('load_sample', payload);
    if (res && typeof res === 'object') {
      loadedSampleObjects.add(res);
    }
    return res;
  },

  // 3-4. Design generation, sequential augmentation & model term generation
  generateDesign(kindOrPayload, params) {
    const payload =
      typeof kindOrPayload === 'string'
        ? { kind: kindOrPayload, params: params || {} }
        : kindOrPayload;
    return invoke('generate_design', payload);
  },

  augmentDesign(payload, opts) {
    return invoke('augment_design', payload, opts);
  },

  generateTerms(factorsOrPayload, orderOrOpts, opts) {
    if (Array.isArray(factorsOrPayload)) {
      return invoke('generate_terms', { factors: factorsOrPayload, order: orderOrOpts }, opts);
    }
    return invoke('generate_terms', factorsOrPayload, orderOrOpts);
  },

  // 5. Design evaluation (Power, VIF, Aliases, Color Map, FDS, SE Grid)
  evaluateDesign(payload, opts) {
    return invoke('evaluate_design', payload, opts);
  },

  // 6-10. Fit summary, ANOVA, Factorial effects, Model reduction, Post-hoc
  fitSummary(payload) {
    return invoke('fit_summary', payload);
  },

  analyzeAnova(tableOrPayload, config) {
    const payload =
      config !== undefined ? { table: tableOrPayload, config } : tableOrPayload;
    return invoke('analyze_anova', payload);
  },

  factorialEffects(payload) {
    return invoke('factorial_effects', payload);
  },

  reduceModel(payload) {
    return invoke('reduce_model', payload);
  },

  postHoc(payload) {
    return invoke('post_hoc', payload);
  },

  // 11-12. Box-Cox & Diagnostics
  computeBoxCox(payload) {
    return invoke('compute_box_cox', payload);
  },

  computeDiagnostics(tableOrPayload, config) {
    const payload =
      config !== undefined ? { table: tableOrPayload, config } : tableOrPayload;
    return invoke('compute_diagnostics', payload);
  },

  // 13. Model Graphs (OneFactor, Interaction, Perturbation, Cube, Surface)
  modelGraphs(payload, opts) {
    return invoke('model_graphs', payload, opts);
  },

  // 14-15. Post-Analysis (Point Prediction & Confirmation)
  pointPrediction(payload) {
    return invoke('point_prediction', payload);
  },

  evaluateConfirmation(payload) {
    return invoke('evaluate_confirmation', payload);
  },

  // 16-18. Optimization (Numerical, Desirability Grid, Overlay Sweet Spot Grid)
  numericalOptimization(payload) {
    return invoke('numerical_optimization', payload);
  },

  desirabilityGrid(payload, opts) {
    return invoke('desirability_grid', payload, opts);
  },

  overlayGrid(payload, opts) {
    return invoke('overlay_grid', payload, opts);
  },

  // 19-22. File I/O (Text & Binary OOXML Base64)
  importText(payload) {
    return invoke('import_text', payload);
  },

  exportText(payload) {
    return invoke('export_text', payload);
  },

  importXlsxBase64(payload) {
    return invoke('import_xlsx_base64', payload);
  },

  exportBinaryBase64(payload) {
    return invoke('export_binary_base64', payload);
  },
};

/* ==========================================================================
   Native Tauri File Helpers, Browser File Download & Academic Clipboard
   ========================================================================== */

function uint8ToBase64(bytes) {
  let binary = '';
  const chunk = 0x8000;
  for (let i = 0; i < bytes.length; i += chunk) {
    binary += String.fromCharCode.apply(null, bytes.subarray(i, i + chunk));
  }
  return btoa(binary);
}

function stringToBase64Utf8(str) {
  const bytes = new TextEncoder().encode(String(str ?? ''));
  return uint8ToBase64(bytes);
}

async function blobToBase64(blob) {
  const buf = await blob.arrayBuffer();
  return uint8ToBase64(new Uint8Array(buf));
}

/**
 * Retrieves and clears the `.doex` or `.dxpx` file passed on launch via Windows file association.
 * Returns `null` in bridge mode or when launched normally without a file argument.
 */
export async function takeLaunchFile() {
  if (!isTauri()) return null;
  try {
    const raw = await window.__TAURI__.core.invoke('take_launch_file');
    return parseEnvelope(raw, 'take_launch_file');
  } catch {
    return null;
  }
}

/**
 * Opens a native Windows Save As dialog via Tauri `save_export_file` and writes decoded bytes.
 */
export async function saveExportNative(filename, base64Data) {
  if (!isTauri()) {
    throw new DoeApiError('saveExportNative requires Tauri runtime', 'save_export_file');
  }
  const raw = await window.__TAURI__.core.invoke('save_export_file', {
    filename: filename || 'luminadoe-export',
    base64Data: String(base64Data || ''),
  });
  return parseEnvelope(raw, 'save_export_file');
}

function triggerBrowserBlobDownload(filename, blob) {
  const url = URL.createObjectURL(blob);
  const a = document.createElement('a');
  a.href = url;
  a.download = filename || 'luminadoe-export';
  a.style.display = 'none';
  document.body.appendChild(a);
  a.click();
  setTimeout(() => {
    a.remove();
    URL.revokeObjectURL(url);
  }, 1500);
  return { saved: true, cancelled: false, path: filename || 'luminadoe-export' };
}

export async function downloadBlob(filename, blob) {
  if (isTauri()) {
    const b64 = await blobToBase64(blob);
    return saveExportNative(filename, b64);
  }
  return triggerBrowserBlobDownload(filename, blob);
}

export async function downloadText(filename, content, mime = 'text/plain;charset=utf-8') {
  if (isTauri()) {
    const b64 = stringToBase64Utf8(content);
    return saveExportNative(filename, b64);
  }
  const blob = new Blob([content], { type: mime });
  return triggerBrowserBlobDownload(filename, blob);
}

export async function downloadBase64(filename, base64, mime = 'application/octet-stream') {
  const cleaned = String(base64 || '').replace(/^data:[^;]+;base64,/, '').replace(/\s+/g, '');
  if (isTauri()) {
    return saveExportNative(filename, cleaned);
  }
  const binary = atob(cleaned);
  const bytes = new Uint8Array(binary.length);
  for (let i = 0; i < binary.length; i++) {
    bytes[i] = binary.charCodeAt(i);
  }
  const blob = new Blob([bytes], { type: mime });
  return triggerBrowserBlobDownload(filename, blob);
}

export function fileToText(file) {
  return new Promise((resolve, reject) => {
    const reader = new FileReader();
    reader.onload = () => resolve(String(reader.result || ''));
    reader.onerror = () => reject(reader.error || new Error('Failed to read file as text'));
    reader.readAsText(file);
  });
}

export function fileToBase64(file) {
  return new Promise((resolve, reject) => {
    const reader = new FileReader();
    reader.onload = () => {
      const result = String(reader.result || '');
      const comma = result.indexOf(',');
      resolve(comma >= 0 ? result.slice(comma + 1) : result);
    };
    reader.onerror = () => reject(reader.error || new Error('Failed to read file as base64'));
    reader.readAsDataURL(file);
  });
}

export async function copyText(text) {
  const str = String(text ?? '');
  if (navigator.clipboard && typeof navigator.clipboard.writeText === 'function') {
    await navigator.clipboard.writeText(str);
    return true;
  }
  const ta = document.createElement('textarea');
  ta.value = str;
  ta.style.cssText = 'position:fixed;left:-9999px;top:-9999px;opacity:0;';
  document.body.appendChild(ta);
  ta.select();
  const ok = document.execCommand('copy');
  ta.remove();
  return ok;
}

function escapeHtml(str) {
  return String(str)
    .replace(/&/g, '&amp;')
    .replace(/</g, '&lt;')
    .replace(/>/g, '&gt;')
    .replace(/"/g, '&quot;');
}

function extractCellText(cell) {
  const input = cell.querySelector('input, select, textarea');
  if (input) {
    if (input.type === 'checkbox') return input.checked ? 'Yes' : 'No';
    return String(input.value ?? '').trim();
  }
  return String(cell.textContent ?? '').replace(/\s+/g, ' ').trim();
}

/**
 * Copies an HTML <table> element as BOTH clean publication-styled HTML
 * (for pasting cleanly into Microsoft Word / Google Docs) AND clean
 * tab-separated text (TSV for pasting cleanly into Microsoft Excel).
 */
export async function copyTableHtml(tableEl) {
  if (!tableEl) throw new Error('copyTableHtml requires a table element');
  const table = tableEl.tagName === 'TABLE' ? tableEl : tableEl.querySelector('table');
  if (!table) throw new Error('No <table> element found to copy');

  const rows = Array.from(table.querySelectorAll('tr'));
  const tsvLines = [];
  const htmlRows = [];

  for (const row of rows) {
    const cells = Array.from(row.children).filter(
      (c) => c.tagName === 'TH' || c.tagName === 'TD'
    );
    if (!cells.length) continue;

    const isHeaderRow =
      row.parentElement?.tagName === 'THEAD' || cells.every((c) => c.tagName === 'TH');
    const isModelOrTotal =
      row.classList.contains('row-model') || row.classList.contains('row-total');

    const tsvCols = [];
    const htmlCells = [];

    for (const cell of cells) {
      const txt = extractCellText(cell);
      tsvCols.push(txt.replace(/\t/g, ' '));

      const tag = cell.tagName === 'TH' ? 'th' : 'td';
      const isNum = cell.classList.contains('num');
      const align = isNum ? 'right' : 'left';
      const bg = isHeaderRow
        ? '#f1f5f9'
        : isModelOrTotal
          ? '#f8fafc'
          : '#ffffff';
      const weight = isHeaderRow || isModelOrTotal ? '700' : '400';
      const borderTop = isHeaderRow
        ? '1.5pt solid #0f172a'
        : row.classList.contains('row-total')
          ? '1pt solid #0f172a'
          : '0.5pt solid #cbd5e1';
      const borderBottom = isHeaderRow
        ? '1pt solid #0f172a'
        : row.classList.contains('row-total')
          ? '1.5pt solid #0f172a'
          : '0.5pt solid #cbd5e1';

      const colspan = cell.colSpan > 1 ? ` colspan="${cell.colSpan}"` : '';
      const rowspan = cell.rowSpan > 1 ? ` rowspan="${cell.rowSpan}"` : '';

      htmlCells.push(
        `<${tag}${colspan}${rowspan} style="padding:5px 9px;text-align:${align};font-weight:${weight};background:${bg};border-top:${borderTop};border-bottom:${borderBottom};color:#0f172a;white-space:nowrap;">${escapeHtml(txt)}</${tag}>`
      );
    }

    tsvLines.push(tsvCols.join('\t'));
    htmlRows.push(`<tr>${htmlCells.join('')}</tr>`);
  }

  const tsv = tsvLines.join('\n');
  const html = `<table style="border-collapse:collapse;font-family:Calibri,Arial,sans-serif;font-size:10.5pt;color:#0f172a;">${htmlRows.join('')}</table>`;

  if (
    navigator.clipboard &&
    typeof navigator.clipboard.write === 'function' &&
    typeof ClipboardItem !== 'undefined'
  ) {
    try {
      const item = new ClipboardItem({
        'text/html': new Blob([html], { type: 'text/html' }),
        'text/plain': new Blob([tsv], { type: 'text/plain' }),
      });
      await navigator.clipboard.write([item]);
      return { html, tsv, rich: true };
    } catch {
      // Fallback to plain TSV below
    }
  }

  await copyText(tsv);
  return { html, tsv, rich: false };
}

export default api;

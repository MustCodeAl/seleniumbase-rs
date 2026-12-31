import { byArea, byBtn, byEl, byIn, byPre, bySel, el, req, wireTablist } from "./dom.js";
import {
  URL_TYPES,
  indentEditor,
  parseSourceFormat,
  readTarget,
  readValue,
  renderStatusCell,
  stepKind,
  writeTarget,
  writeValue,
  type StepRunInfo,
} from "./step_helpers.js";
import type {
  CanonicalStep,
  ExportTarget,
  LogLevel,
  RunStepsRequest,
  RunTsScriptRequest,
  ScriptBrowserOptions,
  ScriptStudioDeps,
} from "./tauri_types.js";

type StudioMode = "ts" | "steps";

interface StudioLogEntry {
  level: LogLevel;
  message: string;
}

interface StudioState {
  mode: StudioMode;
  running: boolean;
  starting: boolean;
  parsing: boolean;
  exporting: boolean;
  activeRunId: number | null;
  finishedIds: Set<number>;
  logs: StudioLogEntry[];
  steps: CanonicalStep[];
  statuses: StepRunInfo[];
  statusCells: HTMLTableCellElement[];
  exportedRust: string;
  escapeArmed: boolean;
  copyTimer: number | null;
}

interface StudioCtx {
  shell: HTMLElement;
  editor: HTMLTextAreaElement;
  deps: ScriptStudioDeps;
  st: StudioState;
}

const STARTER_SCRIPT = [
  "// Sandboxed TypeScript/JavaScript using the sbrs browser API.",
  'await sbrs.open("https://example.com");',
  "const title = await sbrs.title();",
  'console.log("Page title:", title);',
  'await sbrs.assertText("Example Domain", "h1");',
].join("\n");

function showStudioError(msg: string): void {
  const banner = byEl("#studio-error");
  banner.textContent = msg;
  banner.hidden = !msg;
}

const reportStudioError = (err: unknown): void => showStudioError(String(err));

function setBadge(label: string, tone = ""): void {
  const pill = byEl("#studio-console-status");
  pill.textContent = label;
  pill.className = tone ? `status-badge ${tone}` : "status-badge";
}

function syncControls(st: StudioState): void {
  const busy = st.running || st.starting;
  const hasSteps = st.steps.length > 0;
  const tsRun = byBtn("#studio-ts-run-btn");
  const stepsRun = byBtn("#studio-steps-run-btn");
  const parseBtn = byBtn("#studio-parse-btn");
  tsRun.disabled = busy;
  tsRun.setAttribute("aria-busy", String(busy && st.mode === "ts"));
  byBtn("#studio-ts-stop-btn").disabled = !busy;
  stepsRun.disabled = busy || !hasSteps;
  stepsRun.setAttribute("aria-busy", String(busy && st.mode === "steps"));
  byBtn("#studio-steps-stop-btn").disabled = !busy;
  parseBtn.disabled = st.parsing || busy;
  parseBtn.setAttribute("aria-busy", String(st.parsing));
  byBtn("#studio-export-basecase-btn").disabled = !hasSteps || st.exporting;
  byBtn("#studio-export-cdp-btn").disabled = !hasSteps || st.exporting;
  byBtn("#studio-copy-export-btn").disabled = !st.exportedRust;
  byBtn("#studio-console-clear-btn").disabled = st.logs.length === 0;
  byEl("#studio-console-empty").hidden = st.logs.length > 0 || busy;
  byEl("#studio-console-running").hidden = !busy || st.logs.length > 0;
}

function appendLog(st: StudioState, level: LogLevel | string, message: string): void {
  const norm: LogLevel = level === "warn" || level === "error" ? level : "info";
  st.logs.push({ level: norm, message });
  const box = byEl("#studio-console-log");
  box.append(
    el(
      "div",
      { className: `studio-log-line level-${norm}` },
      el("span", { className: "log-tag", textContent: `[${norm.toUpperCase()}]` }),
      document.createTextNode(` ${message}`),
    ),
  );
  box.scrollTop = box.scrollHeight;
  syncControls(st);
}

function readOptions(): ScriptBrowserOptions {
  const parsed = Number.parseInt(byIn("#studio-timeout").value.trim(), 10);
  return {
    headless: byIn("#studio-headless").checked,
    browser: bySel("#studio-browser").value || null,
    timeoutSecs: Number.isFinite(parsed) && parsed > 0 ? parsed : null,
  };
}

function renderStepsTable(st: StudioState): void {
  const body = req("#studio-steps-body", HTMLTableSectionElement);
  body.textContent = "";
  st.statusCells = [];
  const hasSteps = st.steps.length > 0;
  byEl("#studio-steps-empty").hidden = hasSteps;
  byEl("#studio-steps-wrap").hidden = !hasSteps;
  byEl("#studio-steps-meta").textContent = `${st.steps.length} ${st.steps.length === 1 ? "step" : "steps"} loaded`;

  st.steps.forEach((step, idx) => {
    const targetIn = el("input", {
      type: "text",
      className: "step-cell-input font-mono",
      value: readTarget(step),
      placeholder: URL_TYPES.has(stepKind(step)) ? "https://..." : "CSS or XPath selector",
      ariaLabel: `Step ${idx + 1} target or selector`,
    });
    targetIn.addEventListener("input", () => writeTarget(step, targetIn.value));
    const valueIn = el("input", {
      type: "text",
      className: "step-cell-input font-mono",
      value: readValue(step),
      placeholder: "Value or text",
      ariaLabel: `Step ${idx + 1} value`,
    });
    valueIn.addEventListener("input", () => writeValue(step, valueIn.value));
    const statusTd = el("td", { dataLabel: "Status" });
    renderStatusCell(statusTd, st.statuses[idx]);
    st.statusCells.push(statusTd);

    body.append(
      el(
        "tr",
        {},
        el("th", { scope: "row", className: "step-idx font-mono", textContent: String(idx + 1) }),
        el("td", { dataLabel: "Action" }, el("code", { className: "step-type-pill", textContent: stepKind(step) })),
        el("td", { dataLabel: "Target / Selector" }, targetIn),
        el("td", { dataLabel: "Value" }, valueIn),
        statusTd,
      ),
    );
  });
  syncControls(st);
}

async function parseSteps(ctx: StudioCtx): Promise<void> {
  const sourceIn = byArea("#studio-source-input");
  const source = sourceIn.value.trim();
  if (!source) {
    showStudioError("Paste a script or recording before parsing steps.");
    sourceIn.focus();
    return;
  }
  showStudioError("");
  ctx.st.parsing = true;
  byEl("#studio-steps-loading").hidden = false;
  byEl("#studio-steps-empty").hidden = true;
  byBtn("#studio-parse-btn").textContent = "Parsing...";
  syncControls(ctx.st);
  try {
    const res = await ctx.deps.invoke("preview_steps", {
      request: { source, format: parseSourceFormat(bySel("#studio-source-format").value) },
    });
    ctx.st.steps = res.steps.map((s) => ({ ...s }));
    ctx.st.statuses = ctx.st.steps.map(() => ({ status: "pending", elapsedMs: null, message: "" }));
    byEl("#studio-detected-format").textContent = res.format ? `Detected format: ${res.format}` : "Parsed steps ready.";
    const warnList = req("#studio-parse-warnings", HTMLUListElement);
    warnList.textContent = "";
    for (const w of res.warnings) warnList.append(el("li", { textContent: String(w) }));
    warnList.hidden = warnList.childElementCount === 0;
    ctx.st.exportedRust = "";
    const exportCode = byPre("#studio-export-code");
    exportCode.textContent = "";
    exportCode.hidden = true;
    byEl("#studio-export-empty").hidden = false;
    byEl("#studio-export-target").textContent = "No export generated yet";
    byEl("#studio-copy-status").textContent = "";
    renderStepsTable(ctx.st);
  } catch (err: unknown) {
    showStudioError(`Parse failed: ${String(err)}`);
    renderStepsTable(ctx.st);
  } finally {
    ctx.st.parsing = false;
    byEl("#studio-steps-loading").hidden = true;
    byBtn("#studio-parse-btn").textContent = "Parse & Preview Steps";
    syncControls(ctx.st);
  }
}

async function beginRun(ctx: StudioCtx, launch: () => Promise<number>, statusLabel: string): Promise<void> {
  showStudioError("");
  ctx.st.starting = ctx.st.running = true;
  ctx.st.activeRunId = null;
  setBadge("Running", "running");
  ctx.deps.setRunStatus(statusLabel, "running");
  syncControls(ctx.st);
  try {
    const runId = await launch();
    // A fast finish event can arrive before invoke resolves.
    if (!ctx.st.finishedIds.has(runId)) ctx.st.activeRunId = runId;
  } catch (err: unknown) {
    ctx.st.running = false;
    ctx.st.activeRunId = null;
    setBadge("Error", "fail");
    ctx.deps.setRunStatus("Script error", "fail");
    reportStudioError(err);
    appendLog(ctx.st, "error", String(err));
  } finally {
    ctx.st.starting = false;
    syncControls(ctx.st);
  }
}

async function runTsScript(ctx: StudioCtx): Promise<void> {
  if (!ctx.editor.value.trim()) {
    showStudioError("Enter a TypeScript or JavaScript script before running.");
    ctx.editor.focus();
    return;
  }
  const request: RunTsScriptRequest = { source: ctx.editor.value, filename: "script.ts", options: readOptions() };
  await beginRun(ctx, () => ctx.deps.invoke("run_ts_script", { request }), "Running script...");
}

async function runSteps(ctx: StudioCtx): Promise<void> {
  if (!ctx.st.steps.length) {
    showStudioError("Parse steps before starting a live replay.");
    return;
  }
  ctx.st.statuses = ctx.st.steps.map(() => ({ status: "pending", elapsedMs: null, message: "" }));
  ctx.st.statusCells.forEach((cell, i) => renderStatusCell(cell, ctx.st.statuses[i]));
  const request: RunStepsRequest = { steps: ctx.st.steps, options: readOptions() };
  await beginRun(ctx, () => ctx.deps.invoke("run_steps", { request }), "Replaying steps...");
}

async function exportSteps(ctx: StudioCtx, target: ExportTarget): Promise<void> {
  if (!ctx.st.steps.length) return;
  showStudioError("");
  ctx.st.exporting = true;
  const label = target === "cdp" ? "sb_cdp" : "BaseCase";
  byEl("#studio-export-target").textContent = `Generating ${label} Rust code...`;
  syncControls(ctx.st);
  try {
    ctx.st.exportedRust = await ctx.deps.invoke("export_steps_to_rust", { steps: ctx.st.steps, target });
    const codeBox = byPre("#studio-export-code");
    codeBox.textContent = ctx.st.exportedRust;
    codeBox.hidden = !ctx.st.exportedRust;
    byEl("#studio-export-empty").hidden = Boolean(ctx.st.exportedRust);
    byEl("#studio-export-target").textContent = `Target: ${label} (${ctx.st.steps.length} steps)`;
    byEl("#studio-copy-status").textContent = "";
  } catch (err: unknown) {
    showStudioError(`Export failed: ${String(err)}`);
    byEl("#studio-export-target").textContent = "Export failed";
  } finally {
    ctx.st.exporting = false;
    syncControls(ctx.st);
  }
}

async function copyExport(st: StudioState): Promise<void> {
  if (!st.exportedRust) return;
  let copied = false;
  try {
    await navigator.clipboard.writeText(st.exportedRust);
    copied = true;
  } catch {
    // Fall through to selection copy in restricted WebViews.
  }
  if (!copied) {
    const probe = el("textarea", { value: st.exportedRust, className: "visually-hidden" });
    document.body.append(probe);
    probe.select();
    copied = document.execCommand("copy");
    probe.remove();
  }
  if (!copied) {
    showStudioError("Clipboard copy failed. Select the Rust code block to copy manually.");
    return;
  }
  const btn = byBtn("#studio-copy-export-btn");
  btn.textContent = "Copied";
  byEl("#studio-copy-status").textContent = "Copied Rust code to clipboard.";
  if (st.copyTimer !== null) window.clearTimeout(st.copyTimer);
  st.copyTimer = window.setTimeout(() => { btn.textContent = "Copy Rust"; }, 2000);
}

function wireStudioControls(ctx: StudioCtx): void {
  // Keep Tab indentation ergonomic while preserving WCAG 2.1.2 Escape-then-Tab focus exit.
  ctx.editor.addEventListener("keydown", (event: KeyboardEvent) => {
    if (event.key === "Escape") { ctx.st.escapeArmed = true; return; }
    if (event.key === "Tab") {
      if (ctx.st.escapeArmed) { ctx.st.escapeArmed = false; return; }
      event.preventDefault();
      indentEditor(ctx.editor, event.shiftKey);
      return;
    }
    ctx.st.escapeArmed = false;
    if ((event.ctrlKey || event.metaKey) && event.key === "Enter" && !ctx.st.running && !ctx.st.starting) {
      event.preventDefault();
      runTsScript(ctx).catch(reportStudioError);
    }
  });
  ctx.editor.addEventListener("blur", () => { ctx.st.escapeArmed = false; });

  const stopScript = async (): Promise<void> => {
    try { appendLog(ctx.st, "warn", "Stop requested..."); await ctx.deps.invoke("stop_script"); }
    catch (err: unknown) { showStudioError(`Failed to stop script: ${String(err)}`); }
  };

  byBtn("#studio-ts-run-btn").addEventListener("click", () => { runTsScript(ctx).catch(reportStudioError); });
  byBtn("#studio-ts-stop-btn").addEventListener("click", () => { stopScript().catch(reportStudioError); });
  byBtn("#studio-steps-run-btn").addEventListener("click", () => { runSteps(ctx).catch(reportStudioError); });
  byBtn("#studio-steps-stop-btn").addEventListener("click", () => { stopScript().catch(reportStudioError); });
  byBtn("#studio-parse-btn").addEventListener("click", () => { parseSteps(ctx).catch(reportStudioError); });
  byBtn("#studio-export-basecase-btn").addEventListener("click", () => { exportSteps(ctx, "basecase").catch(reportStudioError); });
  byBtn("#studio-export-cdp-btn").addEventListener("click", () => { exportSteps(ctx, "cdp").catch(reportStudioError); });
  byBtn("#studio-copy-export-btn").addEventListener("click", () => { copyExport(ctx.st).catch(reportStudioError); });
  byBtn("#studio-console-clear-btn").addEventListener("click", () => {
    ctx.st.logs = [];
    byEl("#studio-console-log").textContent = "";
    showStudioError("");
    if (!ctx.st.running && !ctx.st.starting) setBadge("Idle");
    syncControls(ctx.st);
  });
}

export async function initScriptStudio(deps: ScriptStudioDeps): Promise<void> {
  const shell = document.querySelector("#studio-shell");
  if (!(shell instanceof HTMLElement)) return;
  const editor = byArea("#studio-ts-editor");
  if (!editor.value.trim()) editor.value = STARTER_SCRIPT;

  const st: StudioState = {
    mode: "ts", running: false, starting: false, parsing: false, exporting: false,
    activeRunId: null, finishedIds: new Set<number>(), logs: [], steps: [], statuses: [],
    statusCells: [], exportedRust: "", escapeArmed: false, copyTimer: null,
  };
  const ctx: StudioCtx = { shell, editor, deps, st };
  wireTablist({
    root: shell,
    tabSelector: '#studio-mode-tablist > [role="tab"]',
    panelSelector: '.studio-mode-stage > [role="tabpanel"]',
    panelDatasetKey: "modePanel",
    onSelect: (tab) => {
      st.mode = tab.dataset.mode === "steps" ? "steps" : "ts";
      shell.dataset.activeMode = st.mode;
      syncControls(st);
    },
  });
  wireStudioControls(ctx);

  const matchesRun = (id: number): boolean => (st.activeRunId === null ? st.starting || st.running : id === st.activeRunId);

  await deps.listen("script-log", ({ payload }) => {
    if (!matchesRun(payload.runId)) return;
    if (st.activeRunId === null) st.activeRunId = payload.runId;
    appendLog(st, payload.level, payload.message);
  });
  await deps.listen("step-progress", ({ payload }) => {
    if (!matchesRun(payload.runId)) return;
    if (st.activeRunId === null) st.activeRunId = payload.runId;
    const i = payload.index;
    if (i < 0 || i >= st.statuses.length) return;
    const nextInfo: StepRunInfo = { status: payload.status, elapsedMs: payload.elapsedMs, message: payload.message ?? "" };
    st.statuses[i] = nextInfo;
    const cell = st.statusCells[i];
    if (cell) renderStatusCell(cell, nextInfo);
  });
  await deps.listen("script-finished", ({ payload }) => {
    if (!matchesRun(payload.runId)) return;
    st.finishedIds.add(payload.runId);
    st.running = st.starting = false;
    st.activeRunId = null;
    const secs = (payload.elapsedMs / 1000).toFixed(2);
    if (payload.cancelled) {
      setBadge(`Stopped (${secs}s)`, "warn"); deps.setRunStatus("Script stopped", "fail");
      appendLog(st, "warn", `Run cancelled after ${secs}s.`);
    } else if (payload.ok) {
      setBadge(`Passed (${secs}s)`, "pass"); deps.setRunStatus(`Script passed (${secs}s)`, "pass");
      appendLog(st, "info", `Run finished in ${secs}s.`);
    } else {
      const detail = payload.error ?? "Script execution failed.";
      setBadge(`Error (${secs}s)`, "fail"); deps.setRunStatus(`Script failed (${secs}s)`, "fail");
      showStudioError(detail); appendLog(st, "error", detail);
    }
    syncControls(st);
  });

  syncControls(st);
}

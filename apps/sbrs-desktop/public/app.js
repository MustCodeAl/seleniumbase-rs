// src/dom.ts
function req(sel, ctor) {
  const found = document.querySelector(sel);
  if (!(found instanceof ctor))
    throw new Error(`Expected ${ctor.name} for "${sel}"`);
  return found;
}
var byEl = (sel) => req(sel, HTMLElement);
var byIn = (sel) => req(sel, HTMLInputElement);
var bySel = (sel) => req(sel, HTMLSelectElement);
var byBtn = (sel) => req(sel, HTMLButtonElement);
var byList = (sel) => req(sel, HTMLUListElement);
var byPre = (sel) => req(sel, HTMLPreElement);
var byArea = (sel) => req(sel, HTMLTextAreaElement);
function el(tag, attrs = {}, ...kids) {
  const node = document.createElement(tag);
  if (attrs.className !== undefined)
    node.className = attrs.className;
  if (attrs.textContent !== undefined)
    node.textContent = attrs.textContent;
  if (attrs.ariaLabel !== undefined)
    node.setAttribute("aria-label", attrs.ariaLabel);
  if (attrs.dataLabel !== undefined)
    node.setAttribute("data-label", attrs.dataLabel);
  if (attrs.scope !== undefined && node instanceof HTMLTableCellElement)
    node.scope = attrs.scope;
  if (node instanceof HTMLInputElement) {
    if (attrs.type !== undefined)
      node.type = attrs.type;
    if (attrs.checked !== undefined)
      node.checked = attrs.checked;
    if (attrs.value !== undefined)
      node.value = attrs.value;
    if (attrs.placeholder !== undefined)
      node.placeholder = attrs.placeholder;
  } else if (node instanceof HTMLTextAreaElement) {
    if (attrs.value !== undefined)
      node.value = attrs.value;
    if (attrs.placeholder !== undefined)
      node.placeholder = attrs.placeholder;
  } else if (node instanceof HTMLButtonElement && (attrs.type === "button" || attrs.type === "submit" || attrs.type === "reset")) {
    node.type = attrs.type;
  }
  for (const kid of kids) {
    if (kid != null)
      node.append(kid);
  }
  return node;
}
function wireTablist(opts) {
  const tabs = [...opts.root.querySelectorAll(opts.tabSelector)].filter((node) => node instanceof HTMLButtonElement);
  const panels = [...opts.root.querySelectorAll(opts.panelSelector)].filter((node) => node instanceof HTMLElement);
  function selectTab(nextTab, focusTab = false) {
    for (const tab of tabs) {
      const active = tab === nextTab;
      tab.ariaSelected = active ? "true" : "false";
      tab.tabIndex = active ? 0 : -1;
      tab.toggleAttribute("focusgroupstart", active);
      const panelId = tab.dataset[opts.panelDatasetKey];
      const panel = panelId ? document.getElementById(panelId) : null;
      if (panel) {
        if (active)
          panel.removeAttribute("hidden");
        else
          panel.setAttribute("hidden", "until-found");
      }
    }
    if (opts.scrollIntoView)
      nextTab.scrollIntoView({ block: "nearest", inline: "nearest" });
    if (focusTab)
      nextTab.focus();
    opts.onSelect?.(nextTab);
  }
  for (const tab of tabs) {
    tab.tabIndex = tab.ariaSelected === "true" ? 0 : -1;
    tab.addEventListener("click", () => selectTab(tab));
    tab.addEventListener("keydown", (event) => {
      const idx = tabs.indexOf(tab);
      const nav = {
        ArrowRight: (idx + 1) % tabs.length,
        ArrowLeft: (idx - 1 + tabs.length) % tabs.length,
        Home: 0,
        End: tabs.length - 1
      };
      const nextIdx = nav[event.key];
      const nextTab = nextIdx !== undefined ? tabs[nextIdx] : undefined;
      if (nextTab) {
        event.preventDefault();
        selectTab(nextTab, true);
      }
    });
  }
  for (const panel of panels) {
    panel.addEventListener("beforematch", () => {
      const tab = tabs.find((t) => t.dataset[opts.panelDatasetKey] === panel.id);
      if (tab)
        selectTab(tab);
    });
  }
}

// src/step_helpers.ts
var URL_TYPES = new Set(["navigate", "assertUrl"]);
var TEXT_TYPES = new Set(["assertText", "assertExactText", "assertTitle"]);
var VALID_FORMATS = new Set(["auto", "selenium-ide", "playwright", "puppeteer", "python-sb"]);
var STATUS_TONES = {
  pending: "pending",
  running: "running",
  passed: "pass",
  skipped: "skipped",
  failed: "fail"
};
var stepKind = (step) => step.type ?? step.step_type ?? "unknown";
function parseSourceFormat(raw) {
  for (const fmt of VALID_FORMATS) {
    if (fmt === raw)
      return fmt;
  }
  return null;
}
function readTarget(step) {
  if (URL_TYPES.has(stepKind(step)))
    return step.url ?? "";
  if (typeof step.selector === "string" && step.selector.trim())
    return step.selector;
  const list = step.target?.selectors ?? [];
  return (list.find((c) => c.syntax !== "aria" && c.unique !== false) ?? list[0])?.value ?? "";
}
function writeTarget(step, raw) {
  const val = raw.trim();
  const field = URL_TYPES.has(stepKind(step)) ? "url" : "selector";
  if (val)
    step[field] = val;
  else
    delete step[field];
}
function readValue(step) {
  const kind = stepKind(step);
  if (TEXT_TYPES.has(kind))
    return step.text ?? "";
  if (kind === "keyPress")
    return step.key ?? "";
  if (kind === "sleep")
    return step.durationMs != null ? String(step.durationMs) : "";
  if (kind === "viewport")
    return step.width != null || step.height != null ? `${step.width ?? ""}x${step.height ?? ""}` : "";
  if (kind === "scroll")
    return step.x != null || step.y != null ? `${step.x ?? 0}, ${step.y ?? 0}` : "";
  if (kind === "select")
    return step.text ?? step.value ?? "";
  if (kind === "unsupported")
    return step.description ?? step.value ?? "";
  return step.value ?? "";
}
function writeValue(step, raw) {
  const kind = stepKind(step);
  const setOpt = (key) => {
    if (raw)
      step[key] = raw;
    else
      delete step[key];
  };
  if (TEXT_TYPES.has(kind))
    return setOpt("text");
  if (kind === "keyPress")
    return setOpt("key");
  if (kind === "unsupported")
    return setOpt("description");
  if (kind === "sleep") {
    const ms = Number(raw);
    if (raw.trim() && Number.isFinite(ms) && ms >= 0)
      step.durationMs = ms;
    else
      delete step.durationMs;
    return;
  }
  if (kind === "viewport" || kind === "scroll") {
    const [a, b] = raw.split(/[xX,\s]+/).map(Number);
    if (a === undefined || b === undefined || !Number.isFinite(a) || !Number.isFinite(b))
      return;
    if (kind === "viewport") {
      step.width = a;
      step.height = b;
    } else {
      step.x = a;
      step.y = b;
    }
    return;
  }
  setOpt("value");
}
function indentEditor(textarea, outdent) {
  const { selectionStart: start, selectionEnd: end, value } = textarea;
  if (!outdent && start === end) {
    textarea.value = `${value.slice(0, start)}  ${value.slice(end)}`;
    textarea.selectionStart = textarea.selectionEnd = start + 2;
    return;
  }
  const lineStart = value.lastIndexOf(`
`, start - 1) + 1;
  let cutFirst = 0;
  let delta = 0;
  const updated = value.slice(lineStart, end).split(`
`).map((line, i) => {
    if (!outdent) {
      delta += 2;
      return `  ${line}`;
    }
    const hit = /^ {1,2}|\t/.exec(line);
    if (!hit)
      return line;
    const n = hit[0].length;
    if (i === 0)
      cutFirst = Math.min(n, start - lineStart);
    delta -= n;
    return line.slice(n);
  });
  textarea.value = `${value.slice(0, lineStart)}${updated.join(`
`)}${value.slice(end)}`;
  textarea.selectionStart = outdent ? Math.max(lineStart, start - cutFirst) : start + 2;
  textarea.selectionEnd = Math.max(textarea.selectionStart, end + delta);
}
function renderStatusCell(cell, info) {
  cell.textContent = "";
  const status = info?.status ?? "pending";
  const wrap = el("div", { className: "step-status-cell" }, el("span", { className: `status-badge ${STATUS_TONES[status]}`, textContent: status }));
  if (typeof info?.elapsedMs === "number") {
    wrap.append(el("span", { className: "step-elapsed font-mono", textContent: `${info.elapsedMs}ms` }));
  }
  if (info?.message)
    wrap.append(el("span", { className: "step-msg", textContent: info.message }));
  cell.append(wrap);
}

// src/script_studio.ts
var STARTER_SCRIPT = [
  "// Sandboxed TypeScript/JavaScript using the sbrs browser API.",
  'await sbrs.open("https://example.com");',
  "const title = await sbrs.title();",
  'console.log("Page title:", title);',
  'await sbrs.assertText("Example Domain", "h1");'
].join(`
`);
function showStudioError(msg) {
  const banner = byEl("#studio-error");
  banner.textContent = msg;
  banner.hidden = !msg;
}
var reportStudioError = (err) => showStudioError(String(err));
function setBadge(label, tone = "") {
  const pill = byEl("#studio-console-status");
  pill.textContent = label;
  pill.className = tone ? `status-badge ${tone}` : "status-badge";
}
function syncControls(st) {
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
function appendLog(st, level, message) {
  const norm = level === "warn" || level === "error" ? level : "info";
  st.logs.push({ level: norm, message });
  const box = byEl("#studio-console-log");
  box.append(el("div", { className: `studio-log-line level-${norm}` }, el("span", { className: "log-tag", textContent: `[${norm.toUpperCase()}]` }), document.createTextNode(` ${message}`)));
  box.scrollTop = box.scrollHeight;
  syncControls(st);
}
function readOptions() {
  const parsed = Number.parseInt(byIn("#studio-timeout").value.trim(), 10);
  return {
    headless: byIn("#studio-headless").checked,
    browser: bySel("#studio-browser").value || null,
    timeoutSecs: Number.isFinite(parsed) && parsed > 0 ? parsed : null
  };
}
function renderStepsTable(st) {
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
      ariaLabel: `Step ${idx + 1} target or selector`
    });
    targetIn.addEventListener("input", () => writeTarget(step, targetIn.value));
    const valueIn = el("input", {
      type: "text",
      className: "step-cell-input font-mono",
      value: readValue(step),
      placeholder: "Value or text",
      ariaLabel: `Step ${idx + 1} value`
    });
    valueIn.addEventListener("input", () => writeValue(step, valueIn.value));
    const statusTd = el("td", { dataLabel: "Status" });
    renderStatusCell(statusTd, st.statuses[idx]);
    st.statusCells.push(statusTd);
    body.append(el("tr", {}, el("th", { scope: "row", className: "step-idx font-mono", textContent: String(idx + 1) }), el("td", { dataLabel: "Action" }, el("code", { className: "step-type-pill", textContent: stepKind(step) })), el("td", { dataLabel: "Target / Selector" }, targetIn), el("td", { dataLabel: "Value" }, valueIn), statusTd));
  });
  syncControls(st);
}
async function parseSteps(ctx) {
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
      request: { source, format: parseSourceFormat(bySel("#studio-source-format").value) }
    });
    ctx.st.steps = res.steps.map((s) => ({ ...s }));
    ctx.st.statuses = ctx.st.steps.map(() => ({ status: "pending", elapsedMs: null, message: "" }));
    byEl("#studio-detected-format").textContent = res.format ? `Detected format: ${res.format}` : "Parsed steps ready.";
    const warnList = req("#studio-parse-warnings", HTMLUListElement);
    warnList.textContent = "";
    for (const w of res.warnings)
      warnList.append(el("li", { textContent: String(w) }));
    warnList.hidden = warnList.childElementCount === 0;
    ctx.st.exportedRust = "";
    const exportCode = byPre("#studio-export-code");
    exportCode.textContent = "";
    exportCode.hidden = true;
    byEl("#studio-export-empty").hidden = false;
    byEl("#studio-export-target").textContent = "No export generated yet";
    byEl("#studio-copy-status").textContent = "";
    renderStepsTable(ctx.st);
  } catch (err) {
    showStudioError(`Parse failed: ${String(err)}`);
    renderStepsTable(ctx.st);
  } finally {
    ctx.st.parsing = false;
    byEl("#studio-steps-loading").hidden = true;
    byBtn("#studio-parse-btn").textContent = "Parse & Preview Steps";
    syncControls(ctx.st);
  }
}
async function beginRun(ctx, launch, statusLabel) {
  showStudioError("");
  ctx.st.starting = ctx.st.running = true;
  ctx.st.activeRunId = null;
  setBadge("Running", "running");
  ctx.deps.setRunStatus(statusLabel, "running");
  syncControls(ctx.st);
  try {
    const runId = await launch();
    if (!ctx.st.finishedIds.has(runId))
      ctx.st.activeRunId = runId;
  } catch (err) {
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
async function runTsScript(ctx) {
  if (!ctx.editor.value.trim()) {
    showStudioError("Enter a TypeScript or JavaScript script before running.");
    ctx.editor.focus();
    return;
  }
  const request = { source: ctx.editor.value, filename: "script.ts", options: readOptions() };
  await beginRun(ctx, () => ctx.deps.invoke("run_ts_script", { request }), "Running script...");
}
async function runSteps(ctx) {
  if (!ctx.st.steps.length) {
    showStudioError("Parse steps before starting a live replay.");
    return;
  }
  ctx.st.statuses = ctx.st.steps.map(() => ({ status: "pending", elapsedMs: null, message: "" }));
  ctx.st.statusCells.forEach((cell, i) => renderStatusCell(cell, ctx.st.statuses[i]));
  const request = { steps: ctx.st.steps, options: readOptions() };
  await beginRun(ctx, () => ctx.deps.invoke("run_steps", { request }), "Replaying steps...");
}
async function exportSteps(ctx, target) {
  if (!ctx.st.steps.length)
    return;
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
  } catch (err) {
    showStudioError(`Export failed: ${String(err)}`);
    byEl("#studio-export-target").textContent = "Export failed";
  } finally {
    ctx.st.exporting = false;
    syncControls(ctx.st);
  }
}
async function copyExport(st) {
  if (!st.exportedRust)
    return;
  let copied = false;
  try {
    await navigator.clipboard.writeText(st.exportedRust);
    copied = true;
  } catch {}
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
  if (st.copyTimer !== null)
    window.clearTimeout(st.copyTimer);
  st.copyTimer = window.setTimeout(() => {
    btn.textContent = "Copy Rust";
  }, 2000);
}
function wireStudioControls(ctx) {
  ctx.editor.addEventListener("keydown", (event) => {
    if (event.key === "Escape") {
      ctx.st.escapeArmed = true;
      return;
    }
    if (event.key === "Tab") {
      if (ctx.st.escapeArmed) {
        ctx.st.escapeArmed = false;
        return;
      }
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
  ctx.editor.addEventListener("blur", () => {
    ctx.st.escapeArmed = false;
  });
  const stopScript = async () => {
    try {
      appendLog(ctx.st, "warn", "Stop requested...");
      await ctx.deps.invoke("stop_script");
    } catch (err) {
      showStudioError(`Failed to stop script: ${String(err)}`);
    }
  };
  byBtn("#studio-ts-run-btn").addEventListener("click", () => {
    runTsScript(ctx).catch(reportStudioError);
  });
  byBtn("#studio-ts-stop-btn").addEventListener("click", () => {
    stopScript().catch(reportStudioError);
  });
  byBtn("#studio-steps-run-btn").addEventListener("click", () => {
    runSteps(ctx).catch(reportStudioError);
  });
  byBtn("#studio-steps-stop-btn").addEventListener("click", () => {
    stopScript().catch(reportStudioError);
  });
  byBtn("#studio-parse-btn").addEventListener("click", () => {
    parseSteps(ctx).catch(reportStudioError);
  });
  byBtn("#studio-export-basecase-btn").addEventListener("click", () => {
    exportSteps(ctx, "basecase").catch(reportStudioError);
  });
  byBtn("#studio-export-cdp-btn").addEventListener("click", () => {
    exportSteps(ctx, "cdp").catch(reportStudioError);
  });
  byBtn("#studio-copy-export-btn").addEventListener("click", () => {
    copyExport(ctx.st).catch(reportStudioError);
  });
  byBtn("#studio-console-clear-btn").addEventListener("click", () => {
    ctx.st.logs = [];
    byEl("#studio-console-log").textContent = "";
    showStudioError("");
    if (!ctx.st.running && !ctx.st.starting)
      setBadge("Idle");
    syncControls(ctx.st);
  });
}
async function initScriptStudio(deps) {
  const shell = document.querySelector("#studio-shell");
  if (!(shell instanceof HTMLElement))
    return;
  const editor = byArea("#studio-ts-editor");
  if (!editor.value.trim())
    editor.value = STARTER_SCRIPT;
  const st = {
    mode: "ts",
    running: false,
    starting: false,
    parsing: false,
    exporting: false,
    activeRunId: null,
    finishedIds: new Set,
    logs: [],
    steps: [],
    statuses: [],
    statusCells: [],
    exportedRust: "",
    escapeArmed: false,
    copyTimer: null
  };
  const ctx = { shell, editor, deps, st };
  wireTablist({
    root: shell,
    tabSelector: '#studio-mode-tablist > [role="tab"]',
    panelSelector: '.studio-mode-stage > [role="tabpanel"]',
    panelDatasetKey: "modePanel",
    onSelect: (tab) => {
      st.mode = tab.dataset.mode === "steps" ? "steps" : "ts";
      shell.dataset.activeMode = st.mode;
      syncControls(st);
    }
  });
  wireStudioControls(ctx);
  const matchesRun = (id) => st.activeRunId === null ? st.starting || st.running : id === st.activeRunId;
  await deps.listen("script-log", ({ payload }) => {
    if (!matchesRun(payload.runId))
      return;
    if (st.activeRunId === null)
      st.activeRunId = payload.runId;
    appendLog(st, payload.level, payload.message);
  });
  await deps.listen("step-progress", ({ payload }) => {
    if (!matchesRun(payload.runId))
      return;
    if (st.activeRunId === null)
      st.activeRunId = payload.runId;
    const i = payload.index;
    if (i < 0 || i >= st.statuses.length)
      return;
    const nextInfo = { status: payload.status, elapsedMs: payload.elapsedMs, message: payload.message ?? "" };
    st.statuses[i] = nextInfo;
    const cell = st.statusCells[i];
    if (cell)
      renderStatusCell(cell, nextInfo);
  });
  await deps.listen("script-finished", ({ payload }) => {
    if (!matchesRun(payload.runId))
      return;
    st.finishedIds.add(payload.runId);
    st.running = st.starting = false;
    st.activeRunId = null;
    const secs = (payload.elapsedMs / 1000).toFixed(2);
    if (payload.cancelled) {
      setBadge(`Stopped (${secs}s)`, "warn");
      deps.setRunStatus("Script stopped", "fail");
      appendLog(st, "warn", `Run cancelled after ${secs}s.`);
    } else if (payload.ok) {
      setBadge(`Passed (${secs}s)`, "pass");
      deps.setRunStatus(`Script passed (${secs}s)`, "pass");
      appendLog(st, "info", `Run finished in ${secs}s.`);
    } else {
      const detail = payload.error ?? "Script execution failed.";
      setBadge(`Error (${secs}s)`, "fail");
      deps.setRunStatus(`Script failed (${secs}s)`, "fail");
      showStudioError(detail);
      appendLog(st, "error", detail);
    }
    syncControls(st);
  });
  syncControls(st);
}

// src/main.ts
var { invoke } = window.__TAURI__.core;
var { listen } = window.__TAURI__.event;
var state = {
  workspace: "",
  snapshot: null,
  selectedTargets: new Set,
  selectedScenarios: new Set,
  targetStatuses: new Map,
  activeRunId: null,
  runQueue: [],
  activeQueueItem: null,
  activeCasePlan: null
};
function showError(msg) {
  const banner = byEl("#status-banner");
  banner.textContent = msg;
  banner.hidden = !msg;
}
var reportError = (err) => showError(String(err));
function setRunStatus(text, kind = "") {
  const pill = byEl("#global-run-status");
  pill.textContent = text;
  pill.className = kind ? `run-pill ${kind}` : "run-pill";
}
wireTablist({
  root: document,
  tabSelector: '.tabs-shell .tablist > [role="tab"]',
  panelSelector: 'main > [role="tabpanel"]',
  panelDatasetKey: "panel",
  scrollIntoView: true
});
async function loadWorkspace(path) {
  showError("");
  try {
    const snapshot = await invoke("inspect_workspace", { path });
    state.workspace = snapshot.root;
    state.snapshot = snapshot;
    byIn("#workspace-path").value = snapshot.root;
    const pkg = snapshot.package_name ? `${snapshot.package_name}${snapshot.package_version ? ` v${snapshot.package_version}` : ""}` : snapshot.root;
    const cli = snapshot.sbrs_binary ? ` · sbrs: ${snapshot.sbrs_binary}` : " · cargo fallback";
    byEl("#project-summary").textContent = `${pkg} · ${snapshot.targets.length} targets · ${snapshot.features.length} feature files${cli}`;
    renderTargets();
    renderBehave();
    renderCasePlans();
    renderLogs();
  } catch (err) {
    reportError(err);
  }
}
var targetKey = (target) => `${target.kind}:${target.name}`;
function visibleTargets() {
  if (!state.snapshot)
    return [];
  const query = byIn("#test-filter").value.trim().toLowerCase();
  const kindFilter = bySel("#kind-filter").value;
  return state.snapshot.targets.filter((t) => {
    if (kindFilter && t.kind !== kindFilter)
      return false;
    if (!query)
      return true;
    return t.name.toLowerCase().includes(query) || t.path.toLowerCase().includes(query) || t.cases.some((c) => c.name.toLowerCase().includes(query));
  });
}
function renderTargets() {
  const list = byList("#target-list");
  list.textContent = "";
  const items = visibleTargets();
  byEl("#targets-empty").hidden = items.length > 0;
  for (const target of items) {
    const key = targetKey(target);
    const checkbox = el("input", { type: "checkbox", checked: state.selectedTargets.has(key) });
    checkbox.addEventListener("change", () => {
      if (checkbox.checked)
        state.selectedTargets.add(key);
      else
        state.selectedTargets.delete(key);
    });
    const label = el("label", { className: "target-label" }, checkbox, document.createTextNode(target.name));
    const meta = el("div", { className: "target-meta" });
    const status = state.targetStatuses.get(key);
    if (status)
      meta.append(el("span", { className: `status-badge ${status}`, textContent: status.toUpperCase() }));
    const kindText = target.kind === "example" ? "example" : target.kind === "unit_suite" ? "lib" : "test";
    const runOne = el("button", { type: "button", className: "btn-secondary", textContent: "Run" });
    runOne.addEventListener("click", () => {
      enqueueRuns([{ target, caseFilter: byIn("#opt-case-filter").value.trim() || null }]);
    });
    meta.append(el("span", { className: "kind-badge", textContent: kindText }), runOne);
    const li = el("li", { className: "target-card" }, el("div", { className: "target-row" }, label, meta));
    if (target.cases.length > 0) {
      const sublist = el("div", { className: "case-sublist" });
      for (const tc of target.cases) {
        const btn = el("button", {
          type: "button",
          className: "case-btn font-mono",
          textContent: tc.ignored ? `${tc.name} [ignored]` : tc.name
        });
        btn.addEventListener("click", () => enqueueRuns([{ target, caseFilter: tc.name, forceIgnored: tc.ignored }]));
        sublist.append(btn);
      }
      li.append(sublist);
    }
    list.append(li);
  }
}
function collectExtraEnv() {
  const raw = byIn("#opt-extra-env").value.trim();
  if (!raw)
    return null;
  const out = {};
  for (const part of raw.split(/\s+/)) {
    const eq = part.indexOf("=");
    if (eq > 0)
      out[part.slice(0, eq)] = part.slice(eq + 1);
  }
  return Object.keys(out).length ? out : null;
}
var baseRunOptions = () => ({
  workspace: state.workspace,
  features: byIn("#opt-features").value.trim() || null,
  include_ignored: byIn("#flag-ignored").checked,
  browser: bySel("#opt-browser").value || null,
  driver_mode: bySel("#opt-mode").value || null,
  proxy: byIn("#opt-proxy").value.trim() || null,
  headless: byIn("#flag-headless").checked,
  demo: byIn("#flag-demo").checked,
  slow: byIn("#flag-slow").checked,
  uc: byIn("#flag-uc").checked,
  reuse_session: byIn("#flag-reuse").checked,
  incognito: byIn("#flag-incognito").checked,
  ad_block: byIn("#flag-adblock").checked,
  esc_end: byIn("#flag-esc-end").checked,
  dashboard: byIn("#flag-dashboard").checked,
  html_report: byIn("#opt-html").value.trim() || null,
  allure_dir: byIn("#opt-allure-dir").value.trim() || null,
  extra_env: collectExtraEnv()
});
function enqueueRuns(jobs) {
  if (!jobs.length) {
    showError("Select at least one test or example to run.");
    return;
  }
  showError("");
  state.runQueue = jobs.map((job) => ({
    key: job.target ? targetKey(job.target) : null,
    request: {
      ...baseRunOptions(),
      mode: job.cliArgs ? "sbrs_cli" : "cargo_target",
      target: job.target ? job.target.name : null,
      target_kind: job.target ? job.target.kind : null,
      filter: job.caseFilter ?? null,
      include_ignored: Boolean(job.forceIgnored) || byIn("#flag-ignored").checked,
      features: job.features ?? (byIn("#opt-features").value.trim() || null),
      cli_args: job.cliArgs ?? null
    }
  }));
  runNextInQueue().catch(reportError);
}
async function runNextInQueue() {
  if (state.activeRunId !== null)
    return;
  const next = state.runQueue.shift();
  if (!next) {
    byBtn("#stop-run-btn").disabled = true;
    byBtn("#run-selected-btn").disabled = false;
    return;
  }
  state.activeQueueItem = next;
  if (next.key) {
    state.targetStatuses.set(next.key, "running");
    renderTargets();
  }
  setRunStatus("Running...", "running");
  byBtn("#stop-run-btn").disabled = false;
  byBtn("#run-selected-btn").disabled = true;
  try {
    state.activeRunId = await invoke("start_run", { request: next.request });
  } catch (err) {
    reportError(err);
    state.activeRunId = null;
    state.runQueue = [];
    setRunStatus("Error", "fail");
    byBtn("#stop-run-btn").disabled = true;
    byBtn("#run-selected-btn").disabled = false;
  }
}
function appendConsole(line, stream) {
  const box = byPre("#console-output");
  const cls = stream === "stderr" ? "log-stderr" : stream === "meta" ? "log-meta" : "";
  box.append(el("span", { className: cls, textContent: `${line}
` }));
  box.scrollTop = box.scrollHeight;
}
function parseTagExpr(expr) {
  const include = [];
  const exclude = [];
  for (const part of expr.trim().split(/[,\s]+/).filter(Boolean)) {
    const neg = part.startsWith("-") || part.startsWith("~");
    const clean = (neg ? part.slice(1) : part).replace(/^@/, "").toLowerCase();
    (neg ? exclude : include).push(clean);
  }
  return { include, exclude };
}
function scenarioMatchesTags(scenario, expr) {
  const tags = scenario.tags.map((t) => t.toLowerCase());
  if (expr.exclude.some((t) => tags.includes(t)))
    return false;
  return !expr.include.length || expr.include.some((t) => tags.includes(t));
}
function renderBehave() {
  const list = byList("#behave-list");
  list.textContent = "";
  const features = state.snapshot?.features ?? [];
  byEl("#behave-empty").hidden = features.length > 0;
  const tagExpr = parseTagExpr(byIn("#behave-tag-filter").value);
  for (const feat of features) {
    const li = el("li", { className: "target-card" }, el("div", { className: "target-row" }, el("strong", { textContent: `${feat.path} -> ${feat.name || "(untitled feature)"}` })));
    for (const sc of feat.scenarios) {
      if (!scenarioMatchesTags(sc, tagExpr))
        continue;
      const key = `${feat.path}::${sc.filter}`;
      const cb = el("input", { type: "checkbox", checked: state.selectedScenarios.has(key) });
      cb.addEventListener("change", () => cb.checked ? state.selectedScenarios.add(key) : state.selectedScenarios.delete(key));
      const tagSuffix = sc.tags.length ? ` [@${sc.tags.join(" @")}]` : "";
      li.append(el("label", { className: "check-chip" }, cb, document.createTextNode(`line ${sc.line}: ${sc.name} -> ${sc.filter}${tagSuffix}`)));
    }
    list.append(li);
  }
}
function renderCasePlans() {
  const list = byList("#caseplan-list");
  list.textContent = "";
  const plans = state.snapshot?.case_plans ?? [];
  byEl("#caseplans-empty").hidden = plans.length > 0;
  for (const plan of plans) {
    const btn = el("button", {
      type: "button",
      className: state.activeCasePlan?.plan_path === plan.plan_path ? "list-item-btn selected" : "list-item-btn"
    }, el("span", { className: "font-mono", textContent: plan.id }), el("span", { className: `status-badge ${plan.exists ? "pass" : ""}`, textContent: plan.exists ? "saved" : "new" }));
    btn.addEventListener("click", () => {
      openCasePlan(plan).catch(reportError);
    });
    list.append(el("li", {}, btn));
  }
}
async function openCasePlan(plan) {
  showError("");
  try {
    const content = await invoke("read_case_plan", { workspace: state.workspace, planPath: plan.plan_path });
    state.activeCasePlan = plan;
    byEl("#active-plan-path").textContent = plan.plan_path;
    byArea("#caseplan-editor").value = content;
    byBtn("#save-caseplan-btn").disabled = false;
    renderCasePlans();
  } catch (err) {
    reportError(err);
  }
}
function renderLogs() {
  const list = byList("#logs-list");
  list.textContent = "";
  const logs = state.snapshot?.logs ?? [];
  byEl("#logs-empty").hidden = logs.length > 0;
  for (const log of logs) {
    const btn = el("button", { type: "button", className: "list-item-btn font-mono", textContent: log.name });
    btn.addEventListener("click", () => {
      previewLogFolder(log).catch(reportError);
    });
    list.append(el("li", {}, btn));
  }
}
async function previewLogFolder(log) {
  showError("");
  const img = req("#log-screenshot", HTMLImageElement);
  const info = byPre("#log-info-text");
  const srcLabel = byEl("#log-page-source-label");
  const srcPre = byPre("#log-page-source");
  img.hidden = info.hidden = srcLabel.hidden = srcPre.hidden = true;
  srcPre.textContent = "";
  byEl("#log-preview").hidden = false;
  try {
    if (log.screenshot_path) {
      const res = await invoke("read_log_artifact", { workspace: state.workspace, artifactPath: log.screenshot_path });
      if (res.image_data_url) {
        img.src = res.image_data_url;
        img.hidden = false;
      }
    }
    if (log.info_path) {
      const res = await invoke("read_log_artifact", { workspace: state.workspace, artifactPath: log.info_path });
      if (res.text) {
        info.textContent = res.text;
        info.hidden = false;
      }
    }
    if (log.page_source_path) {
      const res = await invoke("read_log_artifact", { workspace: state.workspace, artifactPath: log.page_source_path });
      if (res.text) {
        srcLabel.hidden = srcPre.hidden = false;
        srcPre.textContent = res.text;
      }
    }
  } catch (err) {
    reportError(err);
  }
}
function wireControls() {
  req("#workspace-form", HTMLFormElement).addEventListener("submit", (e) => {
    e.preventDefault();
    loadWorkspace(byIn("#workspace-path").value.trim()).catch(reportError);
  });
  byIn("#test-filter").addEventListener("input", renderTargets);
  bySel("#kind-filter").addEventListener("change", renderTargets);
  byIn("#behave-tag-filter").addEventListener("input", renderBehave);
  byBtn("#select-visible-tests").addEventListener("click", () => {
    for (const t of visibleTargets())
      state.selectedTargets.add(targetKey(t));
    renderTargets();
  });
  byBtn("#clear-selected-tests").addEventListener("click", () => {
    state.selectedTargets.clear();
    renderTargets();
  });
  byBtn("#run-selected-btn").addEventListener("click", () => {
    const selected = visibleTargets().filter((t) => state.selectedTargets.has(targetKey(t)));
    enqueueRuns(selected.map((target) => ({ target, caseFilter: byIn("#opt-case-filter").value.trim() || null })));
  });
  byBtn("#stop-run-btn").addEventListener("click", () => {
    state.runQueue = [];
    invoke("stop_run").catch(reportError);
  });
  byBtn("#clear-console-btn").addEventListener("click", () => {
    byPre("#console-output").textContent = "";
  });
  byBtn("#run-behave-btn").addEventListener("click", () => {
    const filters = [...state.selectedScenarios].map((k) => k.split("::")[1]).filter((f) => Boolean(f));
    if (!filters.length) {
      showError("Check at least one scenario to run.");
      return;
    }
    const targets = (state.snapshot?.targets ?? []).filter((t) => t.kind === "integration_test");
    const bddFeat = byIn("#behave-features").value.trim() || "bdd,testing";
    enqueueRuns(targets.flatMap((target) => filters.map((caseFilter) => ({ target, caseFilter, features: bddFeat }))));
  });
  byBtn("#save-caseplan-btn").addEventListener("click", () => {
    const active = state.activeCasePlan;
    if (!active)
      return;
    invoke("write_case_plan", { workspace: state.workspace, planPath: active.plan_path, content: byArea("#caseplan-editor").value }).then(() => {
      active.exists = true;
      renderCasePlans();
      setRunStatus("Saved plan", "pass");
    }).catch(reportError);
  });
  req("#mkrec-form", HTMLFormElement).addEventListener("submit", (e) => {
    e.preventDefault();
    const file = byIn("#mkrec-file").value.trim();
    if (!file)
      return;
    const cliArgs = ["mkrec", file];
    if (byIn("#mkrec-overwrite").checked)
      cliArgs.push("--overwrite");
    if (byIn("#mkrec-behave").checked)
      cliArgs.push("--behave");
    enqueueRuns([{ cliArgs }]);
  });
  byBtn("#launch-recorder-btn").addEventListener("click", () => enqueueRuns([{ cliArgs: ["recorder"] }]));
  byBtn("#list-plugins-btn").addEventListener("click", () => enqueueRuns([{ cliArgs: ["plugin", "list"] }]));
  const dialog = req("#new-feature-dialog", HTMLDialogElement);
  byBtn("#open-new-feature-btn").addEventListener("click", () => dialog.showModal());
  byBtn("#cancel-new-feature").addEventListener("click", () => dialog.close());
  req("#new-feature-form", HTMLFormElement).addEventListener("submit", (e) => {
    e.preventDefault();
    invoke("create_feature_file", {
      workspace: state.workspace,
      name: byIn("#nf-name").value,
      title: byIn("#nf-title").value,
      scenarios: byArea("#nf-scenarios").value.split(`
`)
    }).then(() => {
      dialog.close();
      return loadWorkspace(state.workspace);
    }).catch(reportError);
  });
}
async function init() {
  wireControls();
  await listen("runner-log", ({ payload }) => appendConsole(payload.line, payload.stream));
  await listen("runner-finished", ({ payload }) => {
    if (state.activeQueueItem?.key) {
      state.targetStatuses.set(state.activeQueueItem.key, payload.success ? "pass" : "fail");
      renderTargets();
    }
    const secs = (payload.duration_ms / 1000).toFixed(2);
    appendConsole(`--- Finished in ${secs}s (exit ${payload.exit_code ?? "signal"}${payload.stopped ? ", stopped" : ""}) ---`, "meta");
    state.activeRunId = null;
    if (payload.stopped) {
      setRunStatus("Stopped", "fail");
      state.runQueue = [];
    } else if (payload.success)
      setRunStatus(`Passed (${secs}s)`, "pass");
    else
      setRunStatus(`Failed (${secs}s)`, "fail");
    runNextInQueue().catch(reportError);
    loadWorkspace(state.workspace).catch(reportError);
  });
  await initScriptStudio({ invoke, listen, setRunStatus });
  const initialDir = await invoke("default_workspace");
  await loadWorkspace(initialDir);
}
init().catch(reportError);

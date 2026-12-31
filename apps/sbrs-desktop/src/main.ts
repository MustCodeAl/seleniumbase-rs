import { byArea, byBtn, byEl, byIn, byList, byPre, bySel, el, req, wireTablist } from "./dom.js";
import { initScriptStudio } from "./script_studio.js";
import type {
  CasePlanItem,
  DiscoveredScenario,
  DiscoveredTarget,
  LogFolderItem,
  RunRequest,
  RunStatusKind,
  WorkspaceSnapshot,
} from "./tauri_types.js";

type TargetRunStatus = "running" | "pass" | "fail";

interface RunJob {
  target?: DiscoveredTarget;
  caseFilter?: string | null;
  forceIgnored?: boolean;
  features?: string | null;
  cliArgs?: string[];
}

interface QueueItem {
  key: string | null;
  request: RunRequest;
}

interface TagExpr {
  include: string[];
  exclude: string[];
}

const { invoke } = window.__TAURI__.core;
const { listen } = window.__TAURI__.event;

const state: {
  workspace: string;
  snapshot: WorkspaceSnapshot | null;
  selectedTargets: Set<string>;
  selectedScenarios: Set<string>;
  targetStatuses: Map<string, TargetRunStatus>;
  activeRunId: number | null;
  runQueue: QueueItem[];
  activeQueueItem: QueueItem | null;
  activeCasePlan: CasePlanItem | null;
} = {
  workspace: "", snapshot: null, selectedTargets: new Set(), selectedScenarios: new Set(),
  targetStatuses: new Map(), activeRunId: null, runQueue: [], activeQueueItem: null, activeCasePlan: null,
};

function showError(msg: string): void {
  const banner = byEl("#status-banner");
  banner.textContent = msg;
  banner.hidden = !msg;
}

const reportError = (err: unknown): void => showError(String(err));

function setRunStatus(text: string, kind: RunStatusKind = ""): void {
  const pill = byEl("#global-run-status");
  pill.textContent = text;
  pill.className = kind ? `run-pill ${kind}` : "run-pill";
}

wireTablist({
  root: document,
  tabSelector: '.tabs-shell .tablist > [role="tab"]',
  panelSelector: 'main > [role="tabpanel"]',
  panelDatasetKey: "panel",
  scrollIntoView: true,
});

async function loadWorkspace(path: string): Promise<void> {
  showError("");
  try {
    const snapshot = await invoke("inspect_workspace", { path });
    state.workspace = snapshot.root;
    state.snapshot = snapshot;
    byIn("#workspace-path").value = snapshot.root;
    const pkg = snapshot.package_name
      ? `${snapshot.package_name}${snapshot.package_version ? ` v${snapshot.package_version}` : ""}`
      : snapshot.root;
    const cli = snapshot.sbrs_binary ? ` · sbrs: ${snapshot.sbrs_binary}` : " · cargo fallback";
    byEl("#project-summary").textContent =
      `${pkg} · ${snapshot.targets.length} targets · ${snapshot.features.length} feature files${cli}`;
    renderTargets();
    renderBehave();
    renderCasePlans();
    renderLogs();
  } catch (err: unknown) {
    reportError(err);
  }
}

const targetKey = (target: DiscoveredTarget): string => `${target.kind}:${target.name}`;

function visibleTargets(): DiscoveredTarget[] {
  if (!state.snapshot) return [];
  const query = byIn("#test-filter").value.trim().toLowerCase();
  const kindFilter = bySel("#kind-filter").value;
  return state.snapshot.targets.filter((t) => {
    if (kindFilter && t.kind !== kindFilter) return false;
    if (!query) return true;
    return (
      t.name.toLowerCase().includes(query) ||
      t.path.toLowerCase().includes(query) ||
      t.cases.some((c) => c.name.toLowerCase().includes(query))
    );
  });
}

function renderTargets(): void {
  const list = byList("#target-list");
  list.textContent = "";
  const items = visibleTargets();
  byEl("#targets-empty").hidden = items.length > 0;

  for (const target of items) {
    const key = targetKey(target);
    const checkbox = el("input", { type: "checkbox", checked: state.selectedTargets.has(key) });
    checkbox.addEventListener("change", () => {
      if (checkbox.checked) state.selectedTargets.add(key);
      else state.selectedTargets.delete(key);
    });
    const label = el("label", { className: "target-label" }, checkbox, document.createTextNode(target.name));
    const meta = el("div", { className: "target-meta" });
    const status = state.targetStatuses.get(key);
    if (status) meta.append(el("span", { className: `status-badge ${status}`, textContent: status.toUpperCase() }));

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
          textContent: tc.ignored ? `${tc.name} [ignored]` : tc.name,
        });
        btn.addEventListener("click", () => enqueueRuns([{ target, caseFilter: tc.name, forceIgnored: tc.ignored }]));
        sublist.append(btn);
      }
      li.append(sublist);
    }
    list.append(li);
  }
}

function collectExtraEnv(): Record<string, string> | null {
  const raw = byIn("#opt-extra-env").value.trim();
  if (!raw) return null;
  const out: Record<string, string> = {};
  for (const part of raw.split(/\s+/)) {
    const eq = part.indexOf("=");
    if (eq > 0) out[part.slice(0, eq)] = part.slice(eq + 1);
  }
  return Object.keys(out).length ? out : null;
}

const baseRunOptions = (): Omit<RunRequest, "mode" | "target" | "target_kind" | "filter" | "cli_args"> => ({
  workspace: state.workspace, features: byIn("#opt-features").value.trim() || null,
  include_ignored: byIn("#flag-ignored").checked, browser: bySel("#opt-browser").value || null,
  driver_mode: bySel("#opt-mode").value || null, proxy: byIn("#opt-proxy").value.trim() || null,
  headless: byIn("#flag-headless").checked, demo: byIn("#flag-demo").checked, slow: byIn("#flag-slow").checked,
  uc: byIn("#flag-uc").checked, reuse_session: byIn("#flag-reuse").checked, incognito: byIn("#flag-incognito").checked,
  ad_block: byIn("#flag-adblock").checked, esc_end: byIn("#flag-esc-end").checked, dashboard: byIn("#flag-dashboard").checked,
  html_report: byIn("#opt-html").value.trim() || null, allure_dir: byIn("#opt-allure-dir").value.trim() || null,
  extra_env: collectExtraEnv(),
});

function enqueueRuns(jobs: RunJob[]): void {
  if (!jobs.length) { showError("Select at least one test or example to run."); return; }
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
      cli_args: job.cliArgs ?? null,
    },
  }));
  runNextInQueue().catch(reportError);
}

async function runNextInQueue(): Promise<void> {
  if (state.activeRunId !== null) return;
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
  } catch (err: unknown) {
    reportError(err);
    state.activeRunId = null;
    state.runQueue = [];
    setRunStatus("Error", "fail");
    byBtn("#stop-run-btn").disabled = true;
    byBtn("#run-selected-btn").disabled = false;
  }
}

function appendConsole(line: string, stream: string): void {
  const box = byPre("#console-output");
  const cls = stream === "stderr" ? "log-stderr" : stream === "meta" ? "log-meta" : "";
  box.append(el("span", { className: cls, textContent: `${line}\n` }));
  box.scrollTop = box.scrollHeight;
}

function parseTagExpr(expr: string): TagExpr {
  const include: string[] = [];
  const exclude: string[] = [];
  for (const part of expr.trim().split(/[,\s]+/).filter(Boolean)) {
    const neg = part.startsWith("-") || part.startsWith("~");
    const clean = (neg ? part.slice(1) : part).replace(/^@/, "").toLowerCase();
    (neg ? exclude : include).push(clean);
  }
  return { include, exclude };
}

function scenarioMatchesTags(scenario: DiscoveredScenario, expr: TagExpr): boolean {
  const tags = scenario.tags.map((t) => t.toLowerCase());
  if (expr.exclude.some((t) => tags.includes(t))) return false;
  return !expr.include.length || expr.include.some((t) => tags.includes(t));
}

function renderBehave(): void {
  const list = byList("#behave-list");
  list.textContent = "";
  const features = state.snapshot?.features ?? [];
  byEl("#behave-empty").hidden = features.length > 0;
  const tagExpr = parseTagExpr(byIn("#behave-tag-filter").value);

  for (const feat of features) {
    const li = el(
      "li",
      { className: "target-card" },
      el("div", { className: "target-row" }, el("strong", { textContent: `${feat.path} -> ${feat.name || "(untitled feature)"}` })),
    );
    for (const sc of feat.scenarios) {
      if (!scenarioMatchesTags(sc, tagExpr)) continue;
      const key = `${feat.path}::${sc.filter}`;
      const cb = el("input", { type: "checkbox", checked: state.selectedScenarios.has(key) });
      cb.addEventListener("change", () => (cb.checked ? state.selectedScenarios.add(key) : state.selectedScenarios.delete(key)));
      const tagSuffix = sc.tags.length ? ` [@${sc.tags.join(" @")}]` : "";
      li.append(el("label", { className: "check-chip" }, cb, document.createTextNode(`line ${sc.line}: ${sc.name} -> ${sc.filter}${tagSuffix}`)));
    }
    list.append(li);
  }
}

function renderCasePlans(): void {
  const list = byList("#caseplan-list");
  list.textContent = "";
  const plans = state.snapshot?.case_plans ?? [];
  byEl("#caseplans-empty").hidden = plans.length > 0;

  for (const plan of plans) {
    const btn = el(
      "button",
      {
        type: "button",
        className: state.activeCasePlan?.plan_path === plan.plan_path ? "list-item-btn selected" : "list-item-btn",
      },
      el("span", { className: "font-mono", textContent: plan.id }),
      el("span", { className: `status-badge ${plan.exists ? "pass" : ""}`, textContent: plan.exists ? "saved" : "new" }),
    );
    btn.addEventListener("click", () => { openCasePlan(plan).catch(reportError); });
    list.append(el("li", {}, btn));
  }
}

async function openCasePlan(plan: CasePlanItem): Promise<void> {
  showError("");
  try {
    const content = await invoke("read_case_plan", { workspace: state.workspace, planPath: plan.plan_path });
    state.activeCasePlan = plan;
    byEl("#active-plan-path").textContent = plan.plan_path;
    byArea("#caseplan-editor").value = content;
    byBtn("#save-caseplan-btn").disabled = false;
    renderCasePlans();
  } catch (err: unknown) {
    reportError(err);
  }
}

function renderLogs(): void {
  const list = byList("#logs-list");
  list.textContent = "";
  const logs = state.snapshot?.logs ?? [];
  byEl("#logs-empty").hidden = logs.length > 0;
  for (const log of logs) {
    const btn = el("button", { type: "button", className: "list-item-btn font-mono", textContent: log.name });
    btn.addEventListener("click", () => { previewLogFolder(log).catch(reportError); });
    list.append(el("li", {}, btn));
  }
}

async function previewLogFolder(log: LogFolderItem): Promise<void> {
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
      if (res.image_data_url) { img.src = res.image_data_url; img.hidden = false; }
    }
    if (log.info_path) {
      const res = await invoke("read_log_artifact", { workspace: state.workspace, artifactPath: log.info_path });
      if (res.text) { info.textContent = res.text; info.hidden = false; }
    }
    if (log.page_source_path) {
      const res = await invoke("read_log_artifact", { workspace: state.workspace, artifactPath: log.page_source_path });
      if (res.text) { srcLabel.hidden = srcPre.hidden = false; srcPre.textContent = res.text; }
    }
  } catch (err: unknown) {
    reportError(err);
  }
}

function wireControls(): void {
  req("#workspace-form", HTMLFormElement).addEventListener("submit", (e: SubmitEvent) => {
    e.preventDefault();
    loadWorkspace(byIn("#workspace-path").value.trim()).catch(reportError);
  });
  byIn("#test-filter").addEventListener("input", renderTargets);
  bySel("#kind-filter").addEventListener("change", renderTargets);
  byIn("#behave-tag-filter").addEventListener("input", renderBehave);
  byBtn("#select-visible-tests").addEventListener("click", () => {
    for (const t of visibleTargets()) state.selectedTargets.add(targetKey(t));
    renderTargets();
  });
  byBtn("#clear-selected-tests").addEventListener("click", () => { state.selectedTargets.clear(); renderTargets(); });
  byBtn("#run-selected-btn").addEventListener("click", () => {
    const selected = visibleTargets().filter((t) => state.selectedTargets.has(targetKey(t)));
    enqueueRuns(selected.map((target) => ({ target, caseFilter: byIn("#opt-case-filter").value.trim() || null })));
  });
  byBtn("#stop-run-btn").addEventListener("click", () => { state.runQueue = []; invoke("stop_run").catch(reportError); });
  byBtn("#clear-console-btn").addEventListener("click", () => { byPre("#console-output").textContent = ""; });
  byBtn("#run-behave-btn").addEventListener("click", () => {
    const filters = [...state.selectedScenarios].map((k) => k.split("::")[1]).filter((f): f is string => Boolean(f));
    if (!filters.length) { showError("Check at least one scenario to run."); return; }
    const targets = (state.snapshot?.targets ?? []).filter((t) => t.kind === "integration_test");
    const bddFeat = byIn("#behave-features").value.trim() || "bdd,testing";
    enqueueRuns(targets.flatMap((target) => filters.map((caseFilter) => ({ target, caseFilter, features: bddFeat }))));
  });
  byBtn("#save-caseplan-btn").addEventListener("click", () => {
    const active = state.activeCasePlan;
    if (!active) return;
    invoke("write_case_plan", { workspace: state.workspace, planPath: active.plan_path, content: byArea("#caseplan-editor").value })
      .then(() => { active.exists = true; renderCasePlans(); setRunStatus("Saved plan", "pass"); })
      .catch(reportError);
  });
  req("#mkrec-form", HTMLFormElement).addEventListener("submit", (e: SubmitEvent) => {
    e.preventDefault();
    const file = byIn("#mkrec-file").value.trim();
    if (!file) return;
    const cliArgs = ["mkrec", file];
    if (byIn("#mkrec-overwrite").checked) cliArgs.push("--overwrite");
    if (byIn("#mkrec-behave").checked) cliArgs.push("--behave");
    enqueueRuns([{ cliArgs }]);
  });
  byBtn("#launch-recorder-btn").addEventListener("click", () => enqueueRuns([{ cliArgs: ["recorder"] }]));
  byBtn("#list-plugins-btn").addEventListener("click", () => enqueueRuns([{ cliArgs: ["plugin", "list"] }]));

  const dialog = req("#new-feature-dialog", HTMLDialogElement);
  byBtn("#open-new-feature-btn").addEventListener("click", () => dialog.showModal());
  byBtn("#cancel-new-feature").addEventListener("click", () => dialog.close());
  req("#new-feature-form", HTMLFormElement).addEventListener("submit", (e: SubmitEvent) => {
    e.preventDefault();
    invoke("create_feature_file", {
      workspace: state.workspace,
      name: byIn("#nf-name").value,
      title: byIn("#nf-title").value,
      scenarios: byArea("#nf-scenarios").value.split("\n"),
    })
      .then(() => { dialog.close(); return loadWorkspace(state.workspace); })
      .catch(reportError);
  });
}

async function init(): Promise<void> {
  wireControls();
  await listen("runner-log", ({ payload }) => appendConsole(payload.line, payload.stream));
  await listen("runner-finished", ({ payload }) => {
    if (state.activeQueueItem?.key) {
      state.targetStatuses.set(state.activeQueueItem.key, payload.success ? "pass" : "fail");
      renderTargets();
    }
    const secs = (payload.duration_ms / 1000).toFixed(2);
    appendConsole(
      `--- Finished in ${secs}s (exit ${payload.exit_code ?? "signal"}${payload.stopped ? ", stopped" : ""}) ---`,
      "meta",
    );
    state.activeRunId = null;
    if (payload.stopped) { setRunStatus("Stopped", "fail"); state.runQueue = []; }
    else if (payload.success) setRunStatus(`Passed (${secs}s)`, "pass");
    else setRunStatus(`Failed (${secs}s)`, "fail");
    runNextInQueue().catch(reportError);
    loadWorkspace(state.workspace).catch(reportError);
  });

  await initScriptStudio({ invoke, listen, setRunStatus });
  const initialDir = await invoke("default_workspace");
  await loadWorkspace(initialDir);
}

init().catch(reportError);

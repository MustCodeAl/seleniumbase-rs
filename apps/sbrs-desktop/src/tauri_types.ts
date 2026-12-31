// Tauri IPC command, event, and Step IR contracts for SeleniumBase Commander Desktop.

export type TargetKind = "integration_test" | "example" | "unit_suite";

export interface DiscoveredTestCase {
  name: string;
  line: number;
  ignored: boolean;
}

export interface DiscoveredTarget {
  name: string;
  kind: TargetKind;
  path: string;
  cases: DiscoveredTestCase[];
}

export interface DiscoveredScenario {
  name: string;
  line: number;
  outline: boolean;
  tags: string[];
  filter: string;
}

export interface DiscoveredFeature {
  path: string;
  name: string;
  tags: string[];
  scenarios: DiscoveredScenario[];
}

export interface CasePlanItem {
  id: string;
  plan_path: string;
  exists: boolean;
}

export interface LogFolderItem {
  name: string;
  path: string;
  screenshot_path: string | null;
  info_path: string | null;
  page_source_path: string | null;
}

export interface WorkspaceSnapshot {
  root: string;
  package_name: string | null;
  package_version: string | null;
  sbrs_binary: string | null;
  targets: DiscoveredTarget[];
  features: DiscoveredFeature[];
  case_plans: CasePlanItem[];
  logs: LogFolderItem[];
}

export type RunMode = "cargo_target" | "sbrs_cli";

export interface RunRequest {
  workspace: string;
  mode: RunMode;
  target: string | null;
  target_kind: TargetKind | null;
  filter: string | null;
  features: string | null;
  include_ignored: boolean;
  browser: string | null;
  driver_mode: string | null;
  proxy: string | null;
  headless: boolean;
  demo: boolean;
  slow: boolean;
  uc: boolean;
  reuse_session: boolean;
  incognito: boolean;
  ad_block: boolean;
  esc_end: boolean;
  dashboard: boolean;
  html_report: string | null;
  allure_dir: string | null;
  cli_args: string[] | null;
  extra_env: Record<string, string> | null;
}

export interface RunnerLogEvent {
  run_id: number;
  stream: string;
  line: string;
}

export interface RunnerFinishedEvent {
  run_id: number;
  exit_code: number | null;
  success: boolean;
  stopped: boolean;
  duration_ms: number;
}

export interface LogArtifact {
  text: string | null;
  image_data_url: string | null;
}

export type SourceFormat = "auto" | "selenium-ide" | "playwright" | "puppeteer" | "python-sb";

export type ExportTarget = "basecase" | "cdp";

export type LogLevel = "info" | "warn" | "error";

export type StepStatus = "running" | "passed" | "skipped" | "failed";

export type SelectorSyntax = "css" | "xpath" | "link" | "aria";

export interface SelectorCandidate {
  kind?: string;
  syntax: SelectorSyntax;
  value: string;
  count?: number;
  unique?: boolean;
  aria?: string;
}

export interface StepTarget {
  tag?: string;
  role?: string;
  name?: string;
  text?: string;
  selectors?: SelectorCandidate[];
}

export interface CanonicalStep {
  type?: string;
  step_type?: string;
  id?: string;
  t?: number;
  target?: StepTarget;
  selector?: string;
  url?: string;
  value?: string;
  text?: string;
  key?: string;
  description?: string;
  secret?: string;
  sensitive?: boolean;
  names?: string[];
  x?: number;
  y?: number;
  offsetX?: number;
  offsetY?: number;
  index?: number;
  width?: number;
  height?: number;
  durationMs?: number;
  visible?: boolean;
  navigates?: boolean;
}

export interface ScriptBrowserOptions {
  headless: boolean;
  browser: string | null;
  timeoutSecs: number | null;
}

export interface PreviewStepsRequest {
  source: string;
  format: SourceFormat | null;
}

export interface PreviewStepsResponse {
  format: SourceFormat;
  steps: CanonicalStep[];
  warnings: string[];
}

export interface RunStepsRequest {
  steps: CanonicalStep[];
  options: ScriptBrowserOptions;
}

export interface RunTsScriptRequest {
  source: string;
  filename: string | null;
  options: ScriptBrowserOptions;
}

export interface ScriptLogEvent {
  runId: number;
  level: LogLevel;
  message: string;
}

export interface StepProgressEvent {
  runId: number;
  index: number;
  stepType: string;
  status: StepStatus;
  selector: string | null;
  elapsedMs: number;
  message: string | null;
}

export interface ScriptFinishedEvent {
  runId: number;
  ok: boolean;
  cancelled: boolean;
  elapsedMs: number;
  error: string | null;
}

export interface TauriEvent<T> {
  event: string;
  id: number;
  payload: T;
}

export type UnlistenFn = () => void;

export interface TauriCommandMap {
  default_workspace: { args: undefined; result: string };
  inspect_workspace: { args: { path: string }; result: WorkspaceSnapshot };
  start_run: { args: { request: RunRequest }; result: number };
  stop_run: { args: undefined; result: boolean };
  read_case_plan: { args: { workspace: string; planPath: string }; result: string };
  write_case_plan: { args: { workspace: string; planPath: string; content: string }; result: void };
  create_feature_file: {
    args: { workspace: string; name: string; title: string; scenarios: string[] };
    result: string;
  };
  read_log_artifact: { args: { workspace: string; artifactPath: string }; result: LogArtifact };
  preview_steps: { args: { request: PreviewStepsRequest }; result: PreviewStepsResponse };
  export_steps_to_rust: { args: { steps: CanonicalStep[]; target: ExportTarget }; result: string };
  run_steps: { args: { request: RunStepsRequest }; result: number };
  run_ts_script: { args: { request: RunTsScriptRequest }; result: number };
  stop_script: { args: undefined; result: boolean };
}

export interface TauriEventMap {
  "runner-log": RunnerLogEvent;
  "runner-finished": RunnerFinishedEvent;
  "script-log": ScriptLogEvent;
  "step-progress": StepProgressEvent;
  "script-finished": ScriptFinishedEvent;
}

export type TauriInvoke = <K extends keyof TauriCommandMap>(
  cmd: K,
  ...args: TauriCommandMap[K]["args"] extends undefined ? [] : [args: TauriCommandMap[K]["args"]]
) => Promise<TauriCommandMap[K]["result"]>;

export type TauriListen = <K extends keyof TauriEventMap>(
  event: K,
  handler: (event: TauriEvent<TauriEventMap[K]>) => void,
) => Promise<UnlistenFn>;

export interface TauriGlobal {
  core: { invoke: TauriInvoke };
  event: { listen: TauriListen };
}

export type RunStatusKind = "" | "running" | "pass" | "fail";

export interface ScriptStudioDeps {
  invoke: TauriInvoke;
  listen: TauriListen;
  setRunStatus: (text: string, kind?: RunStatusKind) => void;
}

declare global {
  interface Window {
    __TAURI__: TauriGlobal;
  }
}

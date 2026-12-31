// Step IR field accessors, code editor indentation, and step status badge renderer.

import { el } from "./dom.js";
import type { CanonicalStep, SourceFormat, StepStatus } from "./tauri_types.js";

export type UiStepStatus = "pending" | StepStatus;

export interface StepRunInfo {
  status: UiStepStatus;
  elapsedMs: number | null;
  message: string;
}

export const URL_TYPES = new Set(["navigate", "assertUrl"]);
const TEXT_TYPES = new Set(["assertText", "assertExactText", "assertTitle"]);
const VALID_FORMATS = new Set<SourceFormat>(["auto", "selenium-ide", "playwright", "puppeteer", "python-sb"]);
const STATUS_TONES: Record<UiStepStatus, string> = {
  pending: "pending",
  running: "running",
  passed: "pass",
  skipped: "skipped",
  failed: "fail",
};

export const stepKind = (step: CanonicalStep): string => step.type ?? step.step_type ?? "unknown";

export function parseSourceFormat(raw: string): SourceFormat | null {
  for (const fmt of VALID_FORMATS) {
    if (fmt === raw) return fmt;
  }
  return null;
}

export function readTarget(step: CanonicalStep): string {
  if (URL_TYPES.has(stepKind(step))) return step.url ?? "";
  if (typeof step.selector === "string" && step.selector.trim()) return step.selector;
  const list = step.target?.selectors ?? [];
  return (list.find((c) => c.syntax !== "aria" && c.unique !== false) ?? list[0])?.value ?? "";
}

export function writeTarget(step: CanonicalStep, raw: string): void {
  const val = raw.trim();
  const field: "url" | "selector" = URL_TYPES.has(stepKind(step)) ? "url" : "selector";
  if (val) step[field] = val;
  else delete step[field];
}

export function readValue(step: CanonicalStep): string {
  const kind = stepKind(step);
  if (TEXT_TYPES.has(kind)) return step.text ?? "";
  if (kind === "keyPress") return step.key ?? "";
  if (kind === "sleep") return step.durationMs != null ? String(step.durationMs) : "";
  if (kind === "viewport") return step.width != null || step.height != null ? `${step.width ?? ""}x${step.height ?? ""}` : "";
  if (kind === "scroll") return step.x != null || step.y != null ? `${step.x ?? 0}, ${step.y ?? 0}` : "";
  if (kind === "select") return step.text ?? step.value ?? "";
  if (kind === "unsupported") return step.description ?? step.value ?? "";
  return step.value ?? "";
}

export function writeValue(step: CanonicalStep, raw: string): void {
  const kind = stepKind(step);
  const setOpt = (key: "text" | "key" | "description" | "value"): void => {
    if (raw) step[key] = raw;
    else delete step[key];
  };
  if (TEXT_TYPES.has(kind)) return setOpt("text");
  if (kind === "keyPress") return setOpt("key");
  if (kind === "unsupported") return setOpt("description");
  if (kind === "sleep") {
    const ms = Number(raw);
    if (raw.trim() && Number.isFinite(ms) && ms >= 0) step.durationMs = ms;
    else delete step.durationMs;
    return;
  }
  if (kind === "viewport" || kind === "scroll") {
    const [a, b] = raw.split(/[xX,\s]+/).map(Number);
    if (a === undefined || b === undefined || !Number.isFinite(a) || !Number.isFinite(b)) return;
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

export function indentEditor(textarea: HTMLTextAreaElement, outdent: boolean): void {
  const { selectionStart: start, selectionEnd: end, value } = textarea;
  if (!outdent && start === end) {
    textarea.value = `${value.slice(0, start)}  ${value.slice(end)}`;
    textarea.selectionStart = textarea.selectionEnd = start + 2;
    return;
  }
  const lineStart = value.lastIndexOf("\n", start - 1) + 1;
  let cutFirst = 0;
  let delta = 0;
  const updated = value.slice(lineStart, end).split("\n").map((line, i) => {
    if (!outdent) {
      delta += 2;
      return `  ${line}`;
    }
    const hit = /^ {1,2}|\t/.exec(line);
    if (!hit) return line;
    const n = hit[0].length;
    if (i === 0) cutFirst = Math.min(n, start - lineStart);
    delta -= n;
    return line.slice(n);
  });
  textarea.value = `${value.slice(0, lineStart)}${updated.join("\n")}${value.slice(end)}`;
  textarea.selectionStart = outdent ? Math.max(lineStart, start - cutFirst) : start + 2;
  textarea.selectionEnd = Math.max(textarea.selectionStart, end + delta);
}

export function renderStatusCell(cell: HTMLTableCellElement, info: StepRunInfo | undefined): void {
  cell.textContent = "";
  const status: UiStepStatus = info?.status ?? "pending";
  const wrap = el(
    "div",
    { className: "step-status-cell" },
    el("span", { className: `status-badge ${STATUS_TONES[status]}`, textContent: status }),
  );
  if (typeof info?.elapsedMs === "number") {
    wrap.append(el("span", { className: "step-elapsed font-mono", textContent: `${info.elapsedMs}ms` }));
  }
  if (info?.message) wrap.append(el("span", { className: "step-msg", textContent: info.message }));
  cell.append(wrap);
}

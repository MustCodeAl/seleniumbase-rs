import { execFile, spawn } from "node:child_process";
import type { Dirent } from "node:fs";
import * as fs from "node:fs/promises";
import * as http from "node:http";
import * as os from "node:os";
import * as path from "node:path";

export type ProxyPresetId =
  | "none"
  | "burp"
  | "zap"
  | "mitmproxy"
  | "charles"
  | "proxyman"
  | "custom";

export type BrowserId =
  | "chrome"
  | "chromium"
  | "brave"
  | "edge"
  | "opera"
  | "vivaldi"
  | "firefox"
  | "safari";

export type VisibilityMode = "visible" | "headless";

export type McpServerProfile = "cdp" | "driver" | "sb" | "dev";

export type McpConfigTemplateClientId =
  | "raycast"
  | "cursor"
  | "claude-desktop"
  | "claude"
  | "antigravity";

export interface ExtensionPreferences {
  sbrsPath?: string;
  sbrsMcpPath?: string;
  defaultWorkspace?: string;
  defaultProxyPreset?: string;
}

export interface BrowserOption {
  id: BrowserId;
  title: string;
  supportsDevtools: boolean;
  note: string;
}

export interface ProxyPresetOption {
  id: ProxyPresetId;
  title: string;
  address?: string;
}

export const BROWSER_OPTIONS: readonly BrowserOption[] = [
  { id: "chrome", title: "Google Chrome", supportsDevtools: true, note: "Pure CDP DevTools" },
  { id: "chromium", title: "Chromium", supportsDevtools: true, note: "Pure CDP DevTools" },
  { id: "brave", title: "Brave", supportsDevtools: true, note: "Pure CDP DevTools" },
  { id: "edge", title: "Microsoft Edge", supportsDevtools: true, note: "Pure CDP DevTools" },
  { id: "opera", title: "Opera", supportsDevtools: true, note: "Pure CDP DevTools" },
  { id: "vivaldi", title: "Vivaldi", supportsDevtools: true, note: "Pure CDP DevTools" },
  { id: "firefox", title: "Firefox", supportsDevtools: true, note: "WebDriver BiDi DevTools" },
  {
    id: "safari",
    title: "Safari",
    supportsDevtools: false,
    note: "Launches via sbrs open (safaridriver; sbrs devtools does not support Safari)",
  },
];

export const PROXY_PRESETS: readonly ProxyPresetOption[] = [
  { id: "none", title: "None (Direct Connection)" },
  { id: "burp", title: "Burp Suite (127.0.0.1:8080)", address: "http://127.0.0.1:8080" },
  { id: "zap", title: "OWASP ZAP (127.0.0.1:8080)", address: "http://127.0.0.1:8080" },
  { id: "mitmproxy", title: "mitmproxy (127.0.0.1:8080)", address: "http://127.0.0.1:8080" },
  { id: "charles", title: "Charles Proxy (127.0.0.1:8888)", address: "http://127.0.0.1:8888" },
  { id: "proxyman", title: "Proxyman (127.0.0.1:9090)", address: "http://127.0.0.1:9090" },
  { id: "custom", title: "Custom Proxy Address" },
];

export const MCP_SERVER_PROFILES: readonly { id: McpServerProfile; title: string; summary: string }[] = [
  { id: "cdp", title: "CDP (Pure DevTools)", summary: "Chrome over CDP without WebDriver" },
  { id: "driver", title: "Driver (WebDriver)", summary: "Driver() toolset over WebDriver" },
  { id: "sb", title: "SB (Full WebDriver)", summary: "Full BaseCase/SB() WebDriver toolset" },
  { id: "dev", title: "Dev (No Browser)", summary: "Library, CLI, and diagnostics tools only" },
];

const DEFAULT_COMMAND_TIMEOUT_MS = 15_000;
export const TEST_RUN_TIMEOUT_MS = 300_000;
export const DEFAULT_MCP_HTTP_LISTEN = "127.0.0.1:8931";
const MAX_EXEC_BUFFER_BYTES = 10 * 1024 * 1024;
const MAX_PREVIEW_BYTES = 64 * 1024;

export type SbrsErrorKind = "not_found" | "timeout" | "exit_error" | "validation" | "io";

export class SbrsError extends Error {
  readonly kind: SbrsErrorKind;
  readonly title: string;
  readonly remediation: string;
  readonly command?: string;
  readonly args?: readonly string[];
  readonly exitCode?: number | null;
  readonly stdout: string;
  readonly stderr: string;

  constructor(params: {
    kind: SbrsErrorKind;
    title: string;
    message: string;
    remediation: string;
    command?: string;
    args?: readonly string[];
    exitCode?: number | null;
    stdout?: string;
    stderr?: string;
  }) {
    super(params.message);
    this.name = "SbrsError";
    this.kind = params.kind;
    this.title = params.title;
    this.remediation = params.remediation;
    this.command = params.command;
    this.args = params.args;
    this.exitCode = params.exitCode;
    this.stdout = params.stdout ?? "";
    this.stderr = params.stderr ?? "";
  }
}

export interface CommandResult {
  command: string;
  args: readonly string[];
  stdout: string;
  stderr: string;
  exitCode: number;
  durationMs: number;
}

export interface RunCommandOptions {
  cwd?: string;
  timeoutMs?: number;
  env?: Record<string, string>;
  allowNonZeroExit?: boolean;
}

export interface DevtoolsLaunchOptions {
  browser: BrowserId;
  url?: string;
  proxyPreset: ProxyPresetId;
  customProxy?: string;
  visibility: VisibilityMode;
  port: string;
}

export interface DevtoolsLaunchResult {
  pid: number;
  command: string;
  args: readonly string[];
  mode: "devtools" | "open";
  httpEndpoint?: string;
  wsEndpoint?: string;
  browserName?: string;
  rawOutput: string;
}

export interface LocalTestTarget {
  id: string;
  name: string;
  kind: "rust_test" | "scenario";
  filePath?: string;
  subtitle: string;
}

export type ArtifactCategory =
  | "screenshot"
  | "page_source"
  | "console_log"
  | "har"
  | "json"
  | "video"
  | "other";

export interface LogArtifact {
  id: string;
  fileName: string;
  relativePath: string;
  path: string;
  testCase: string;
  category: ArtifactCategory;
  sizeBytes: number;
  modifiedAtMs: number;
}

export interface PluginCapability {
  name: string;
  risk: string;
  enforced: boolean;
  requiresOperator: boolean;
  optional: boolean;
}

export interface PluginSummary {
  name: string;
  source: "built-in" | "installed" | "catalog";
  sourceLabel: string;
  category: string;
  enabled: boolean;
  installed: boolean;
  version?: string;
  summary: string;
  highestRisk?: string;
  capabilities: PluginCapability[];
}

export interface McpClientStatus {
  id: string;
  title: string;
  configPath?: string;
  configFound: boolean;
  projectPath?: string;
  projectFound: boolean;
  program?: string;
  writes: string;
  registered: string;
  docsUrl: string;
}

export interface McpHttpProbe {
  listenAddr: string;
  endpointUrl: string;
  reachable: boolean;
  statusCode?: number;
  detail: string;
}

const ANSI_ESCAPE_RE = new RegExp(`${String.fromCharCode(27)}\\[[0-9;]*[A-Za-z]`, "g");
const PLUGIN_NAME_RE = /^[a-z0-9][a-z0-9_-]{0,63}$/;
const PROXY_HOSTPORT_RE = /^[A-Za-z0-9._:[\]-]+:[0-9]{1,5}$/;
const CONTROL_CHAR_RE = /[\x00-\x1f\x7f]/;

export function stripAnsi(input: string): string {
  return input.replace(ANSI_ESCAPE_RE, "");
}

function expandHomePath(rawPath: string): string {
  const trimmed = rawPath.trim();
  if (trimmed === "~") {
    return os.homedir();
  }
  if (trimmed.startsWith("~/") || trimmed.startsWith("~\\")) {
    return path.join(os.homedir(), trimmed.slice(2));
  }
  return trimmed;
}

export function resolveBinaryPaths(prefs: ExtensionPreferences): {
  sbrsBin: string;
  sbrsMcpBin: string;
} {
  const sbrsBin = prefs.sbrsPath?.trim() ? expandHomePath(prefs.sbrsPath) : "sbrs";
  if (prefs.sbrsMcpPath?.trim()) {
    return { sbrsBin, sbrsMcpBin: expandHomePath(prefs.sbrsMcpPath) };
  }
  if (sbrsBin !== "sbrs" && path.isAbsolute(sbrsBin)) {
    const ext = path.extname(sbrsBin);
    return {
      sbrsBin,
      sbrsMcpBin: path.join(path.dirname(sbrsBin), `sbrs-mcp${ext}`),
    };
  }
  return { sbrsBin, sbrsMcpBin: "sbrs-mcp" };
}

export function resolveWorkspaceDirectory(rawWorkspace: string | undefined): string {
  if (!rawWorkspace || rawWorkspace.trim().length === 0) {
    return os.homedir();
  }
  return expandHomePath(rawWorkspace);
}

/**
 * Raycast GUI processes on macOS often inherit a minimal PATH without Homebrew, Cargo, or mise.
 * Extending PATH keeps default `sbrs` and `sbrs-mcp` lookups reliable without shell invocation.
 */
function buildChildEnv(extra?: Record<string, string>): NodeJS.ProcessEnv {
  const home = os.homedir();
  const sep = path.delimiter;
  const currentPath = process.env.PATH ?? "";
  const existingSegments = new Set(currentPath.split(sep).filter(Boolean));
  const standardDirs =
    process.platform === "win32"
      ? [path.join(home, ".cargo", "bin")]
      : [
          "/opt/homebrew/bin",
          "/usr/local/bin",
          path.join(home, ".local", "share", "mise", "shims"),
          path.join(home, ".cargo", "bin"),
          path.join(home, ".local", "bin"),
          "/usr/bin",
          "/bin",
        ];

  const merged = [...existingSegments];
  for (const dir of standardDirs) {
    if (!existingSegments.has(dir)) {
      merged.push(dir);
    }
  }

  return {
    ...process.env,
    PATH: merged.join(sep),
    NO_COLOR: "1",
    CLICOLOR: "0",
    ...extra,
  };
}

function validateBinaryPath(raw: string): string {
  const trimmed = raw.trim();
  if (!trimmed || CONTROL_CHAR_RE.test(trimmed)) {
    throw new SbrsError({
      kind: "validation",
      title: "Invalid binary path",
      message: "Binary path must be non-empty and contain no control characters.",
      remediation: "Set a valid sbrs or sbrs-mcp executable path in extension preferences.",
    });
  }
  return expandHomePath(trimmed);
}

export function validateOptionalUrl(raw: string | undefined): string | undefined {
  const trimmed = raw?.trim() ?? "";
  if (!trimmed) {
    return undefined;
  }
  if (CONTROL_CHAR_RE.test(trimmed) || /\s/.test(trimmed)) {
    throw new SbrsError({
      kind: "validation",
      title: "Invalid URL",
      message: "URL cannot contain spaces or control characters.",
      remediation: "Provide a complete URL such as https://example.com.",
    });
  }
  const candidate = trimmed.includes("://") || trimmed.startsWith("about:") ? trimmed : `https://${trimmed}`;
  let parsed: URL;
  try {
    parsed = new URL(candidate);
  } catch {
    throw new SbrsError({
      kind: "validation",
      title: "Invalid URL",
      message: `Could not parse URL: ${trimmed}`,
      remediation: "Enter a valid http, https, about, or file URL.",
    });
  }
  const allowedProtocols = new Set(["http:", "https:", "about:", "file:"]);
  if (!allowedProtocols.has(parsed.protocol)) {
    throw new SbrsError({
      kind: "validation",
      title: "Unsupported URL scheme",
      message: `Scheme ${parsed.protocol} is not allowed.`,
      remediation: "Use http://, https://, about:, or file:// URLs only.",
    });
  }
  return parsed.toString();
}

export function validatePort(raw: string): number {
  const trimmed = raw.trim();
  if (!/^[0-9]{1,5}$/.test(trimmed)) {
    throw new SbrsError({
      kind: "validation",
      title: "Invalid DevTools port",
      message: `Port "${trimmed}" must be an integer between 0 and 65535.`,
      remediation: "Use 9222 for the default DevTools port or 0 to assign a free port.",
    });
  }
  const port = Number.parseInt(trimmed, 10);
  if (port < 0 || port > 65535) {
    throw new SbrsError({
      kind: "validation",
      title: "Invalid DevTools port",
      message: `Port ${port} is out of range (0 to 65535).`,
      remediation: "Enter a port between 0 and 65535.",
    });
  }
  return port;
}

export function resolveProxyAddress(preset: ProxyPresetId, customProxy?: string): string | undefined {
  if (preset === "none") {
    return undefined;
  }
  if (preset !== "custom") {
    const found = PROXY_PRESETS.find((item) => item.id === preset);
    return found?.address;
  }
  const trimmed = customProxy?.trim() ?? "";
  if (!trimmed) {
    throw new SbrsError({
      kind: "validation",
      title: "Custom proxy address required",
      message: "Custom proxy preset was selected without an address.",
      remediation: "Enter host:port (for example 127.0.0.1:8080) or scheme://host:port.",
    });
  }
  if (CONTROL_CHAR_RE.test(trimmed) || /\s/.test(trimmed) || /[;|&`$<>]/.test(trimmed)) {
    throw new SbrsError({
      kind: "validation",
      title: "Invalid proxy address",
      message: "Proxy address contains disallowed characters.",
      remediation: "Use host:port or http://host:port / socks5://host:port.",
    });
  }
  if (trimmed.includes("://")) {
    let parsed: URL;
    try {
      parsed = new URL(trimmed);
    } catch {
      throw new SbrsError({
        kind: "validation",
        title: "Invalid proxy URL",
        message: `Could not parse proxy URL: ${trimmed}`,
        remediation: "Use http://127.0.0.1:8080 or socks5://127.0.0.1:9050.",
      });
    }
    const allowed = new Set(["http:", "https:", "socks5:", "socks5h:", "socks4:"]);
    if (!allowed.has(parsed.protocol) || !parsed.hostname) {
      throw new SbrsError({
        kind: "validation",
        title: "Unsupported proxy protocol",
        message: `Proxy protocol ${parsed.protocol} is not supported.`,
        remediation: "Use http://, https://, socks4://, socks5://, or socks5h://.",
      });
    }
    return trimmed;
  }
  if (!PROXY_HOSTPORT_RE.test(trimmed)) {
    throw new SbrsError({
      kind: "validation",
      title: "Invalid proxy address",
      message: `Proxy "${trimmed}" must match host:port or scheme://host:port.`,
      remediation: "Example: 127.0.0.1:8080 or http://127.0.0.1:8080.",
    });
  }
  return trimmed;
}

export function validatePluginName(name: string): string {
  const trimmed = name.trim();
  if (!PLUGIN_NAME_RE.test(trimmed)) {
    throw new SbrsError({
      kind: "validation",
      title: "Invalid plugin name",
      message: `Plugin name "${trimmed}" is not valid.`,
      remediation: "Use lowercase letters, digits, hyphens, or underscores starting with an alphanumeric character.",
    });
  }
  return trimmed;
}

export function validateTestFilter(filter: string): string {
  const trimmed = filter.trim();
  if (!trimmed || CONTROL_CHAR_RE.test(trimmed) || trimmed.startsWith("-")) {
    throw new SbrsError({
      kind: "validation",
      title: "Invalid test filter",
      message: "Test filter must be non-empty, contain no control characters, and not start with '-'.",
      remediation: "Enter a Rust test name or substring filter.",
    });
  }
  return trimmed;
}

export function formatCommandPreview(binary: string, args: readonly string[]): string {
  const parts = [binary, ...args].map((part) => {
    if (/^[A-Za-z0-9_./:=+-]+$/.test(part)) {
      return part;
    }
    return JSON.stringify(part);
  });
  return parts.join(" ");
}

export function buildDevtoolsCommand(options: DevtoolsLaunchOptions): {
  args: string[];
  mode: "devtools" | "open";
} {
  const validatedUrl = validateOptionalUrl(options.url);
  const proxy = resolveProxyAddress(options.proxyPreset, options.customProxy);

  const sharedFlags: string[] = ["--browser", options.browser];
  sharedFlags.push(options.visibility === "headless" ? "--headless" : "--headed");
  if (proxy) {
    sharedFlags.push("--proxy", proxy);
  }

  if (options.browser === "safari") {
    return {
      mode: "open",
      args: [...sharedFlags, "open", validatedUrl ?? "about:blank"],
    };
  }

  const port = validatePort(options.port);
  if (validatedUrl) {
    sharedFlags.push("--start-page", validatedUrl);
  }
  return {
    mode: "devtools",
    args: [...sharedFlags, "devtools", "--port", String(port), "--json"],
  };
}

export function runBinary(
  binary: string,
  args: readonly string[],
  options: RunCommandOptions = {},
): Promise<CommandResult> {
  const validatedBinary = validateBinaryPath(binary);
  const timeoutMs = options.timeoutMs ?? DEFAULT_COMMAND_TIMEOUT_MS;
  const startedAt = Date.now();

  return new Promise((resolve, reject) => {
    execFile(
      validatedBinary,
      [...args],
      {
        cwd: options.cwd,
        env: buildChildEnv(options.env),
        timeout: timeoutMs,
        maxBuffer: MAX_EXEC_BUFFER_BYTES,
        windowsHide: true,
      },
      (error, stdoutRaw, stderrRaw) => {
        const stdout = stripAnsi(String(stdoutRaw ?? ""));
        const stderr = stripAnsi(String(stderrRaw ?? ""));
        const durationMs = Date.now() - startedAt;

        if (!error) {
          resolve({
            command: validatedBinary,
            args,
            stdout,
            stderr,
            exitCode: 0,
            durationMs,
          });
          return;
        }

        const errWithCode = error as NodeJS.ErrnoException & {
          killed?: boolean;
          signal?: NodeJS.Signals | null;
          code?: string | number;
        };

        if (errWithCode.code === "ENOENT") {
          reject(
            new SbrsError({
              kind: "not_found",
              title: `Executable not found: ${validatedBinary}`,
              message: `Could not locate "${validatedBinary}".`,
              remediation:
                "Install seleniumbase-rs CLI (sbrs / sbrs-mcp) or set the absolute binary path in Raycast Extension Preferences.",
              command: validatedBinary,
              args,
              stdout,
              stderr,
            }),
          );
          return;
        }

        if (errWithCode.killed && errWithCode.signal === "SIGTERM") {
          reject(
            new SbrsError({
              kind: "timeout",
              title: "Command timed out",
              message: `${path.basename(validatedBinary)} exceeded the ${Math.round(timeoutMs / 1000)}s timeout.`,
              remediation: "Check if a browser prompt or long test run is blocking completion.",
              command: validatedBinary,
              args,
              exitCode: null,
              stdout,
              stderr,
            }),
          );
          return;
        }

        const exitCode = typeof errWithCode.code === "number" ? errWithCode.code : 1;
        if (options.allowNonZeroExit) {
          resolve({
            command: validatedBinary,
            args,
            stdout,
            stderr,
            exitCode,
            durationMs,
          });
          return;
        }

        const detail = firstDiagnosticLine(stderr) || firstDiagnosticLine(stdout) || error.message;
        reject(
          new SbrsError({
            kind: "exit_error",
            title: `${path.basename(validatedBinary)} exited with status ${exitCode}`,
            message: detail,
            remediation: "Inspect the error details or verify binary flags and workspace configuration.",
            command: validatedBinary,
            args,
            exitCode,
            stdout,
            stderr,
          }),
        );
      },
    );
  });
}

export function parseDevtoolsJsonLine(line: string): {
  httpEndpoint?: string;
  wsEndpoint?: string;
  browserName?: string;
} | undefined {
  const clean = stripAnsi(line).trim();
  if (!clean.startsWith("{")) {
    return undefined;
  }
  const parsed = JSON.parse(clean) as Record<string, unknown>;
  const httpEndpoint =
    typeof parsed.http_endpoint === "string"
      ? parsed.http_endpoint
      : typeof parsed.http_url === "string"
        ? parsed.http_url
        : typeof parsed.url === "string"
          ? parsed.url
          : undefined;
  const wsEndpoint =
    typeof parsed.ws_endpoint === "string"
      ? parsed.ws_endpoint
      : typeof parsed.websocket_url === "string"
        ? parsed.websocket_url
        : typeof parsed.ws_url === "string"
          ? parsed.ws_url
          : typeof parsed.browser_ws_url === "string"
            ? parsed.browser_ws_url
            : undefined;
  const browserName = typeof parsed.browser === "string" ? parsed.browser : undefined;
  return { httpEndpoint, wsEndpoint, browserName };
}

export function launchDevtoolsSession(
  sbrsBin: string,
  options: DevtoolsLaunchOptions,
  cwd?: string,
): Promise<DevtoolsLaunchResult> {
  const validatedBinary = validateBinaryPath(sbrsBin);
  const { args, mode } = buildDevtoolsCommand(options);

  return new Promise((resolve, reject) => {
    const child = spawn(validatedBinary, args, {
      cwd,
      env: buildChildEnv(),
      detached: true,
      shell: false,
      stdio: ["ignore", "pipe", "pipe"],
      windowsHide: false,
    });

    let settled = false;
    let stdoutBuf = "";
    let stderrBuf = "";

    const finish = (result: DevtoolsLaunchResult): void => {
      if (settled) {
        return;
      }
      settled = true;
      clearTimeout(timer);
      child.stdout?.removeAllListeners();
      child.stderr?.removeAllListeners();
      child.stdout?.destroy();
      child.stderr?.destroy();
      child.unref();
      resolve(result);
    };

    const fail = (err: SbrsError): void => {
      if (settled) {
        return;
      }
      settled = true;
      clearTimeout(timer);
      reject(err);
    };

    const tryParseDevtoolsJson = (): void => {
      const newlineIdx = stdoutBuf.indexOf("\n");
      if (newlineIdx === -1) {
        return;
      }
      const line = stripAnsi(stdoutBuf.slice(0, newlineIdx)).trim();
      if (!line.startsWith("{")) {
        return;
      }
      try {
        const parsed = parseDevtoolsJsonLine(line);
        if (!parsed) {
          return;
        }
        finish({
          pid: child.pid ?? 0,
          command: validatedBinary,
          args,
          mode,
          httpEndpoint: parsed.httpEndpoint,
          wsEndpoint: parsed.wsEndpoint,
          browserName: parsed.browserName,
          rawOutput: line,
        });
      } catch {
        // Wait for complete output or timeout if stdout is plain text.
      }
    };

    child.stdout?.on("data", (chunk: Buffer) => {
      stdoutBuf += chunk.toString("utf8");
      if (mode === "devtools") {
        tryParseDevtoolsJson();
      }
    });

    child.stderr?.on("data", (chunk: Buffer) => {
      stderrBuf += chunk.toString("utf8");
    });

    child.once("error", (err: NodeJS.ErrnoException) => {
      if (err.code === "ENOENT") {
        fail(
          new SbrsError({
            kind: "not_found",
            title: `Executable not found: ${validatedBinary}`,
            message: `Could not launch "${validatedBinary}".`,
            remediation: "Set the absolute path to sbrs in Raycast Extension Preferences.",
            command: validatedBinary,
            args,
          }),
        );
        return;
      }
      fail(
        new SbrsError({
          kind: "io",
          title: "Failed to start browser session",
          message: err.message,
          remediation: "Verify executable permissions and browser installation.",
          command: validatedBinary,
          args,
        }),
      );
    });

    child.once("exit", (code) => {
      if (settled) {
        return;
      }
      if (code === 0) {
        finish({
          pid: child.pid ?? 0,
          command: validatedBinary,
          args,
          mode,
          rawOutput: stripAnsi(stdoutBuf).trim(),
        });
        return;
      }
      const cleanErr = stripAnsi(stderrBuf).trim();
      const cleanOut = stripAnsi(stdoutBuf).trim();
      fail(
        new SbrsError({
          kind: "exit_error",
          title: `sbrs exited with status ${code ?? 1}`,
          message: firstDiagnosticLine(cleanErr) || firstDiagnosticLine(cleanOut) || "Browser failed to launch.",
          remediation: "Check that the selected browser is installed and the DevTools port is free.",
          command: validatedBinary,
          args,
          exitCode: code,
          stdout: cleanOut,
          stderr: cleanErr,
        }),
      );
    });

    const timer = setTimeout(() => {
      finish({
        pid: child.pid ?? 0,
        command: validatedBinary,
        args,
        mode,
        rawOutput: stripAnsi(stdoutBuf).trim(),
      });
    }, mode === "devtools" ? 4_000 : 1_500);
  });
}

export function parseTestListOutput(stdout: string): LocalTestTarget[] {
  const seen = new Set<string>();
  const targets: LocalTestTarget[] = [];

  for (const rawLine of stdout.split(/\r?\n/)) {
    const line = rawLine.trim();
    if (!line) {
      continue;
    }
    const testMatch = /^([A-Za-z0-9_:$#-]+):\s+test$/.exec(line);
    if (testMatch?.[1]) {
      const name = testMatch[1];
      const id = `rust_test:${name}`;
      if (!seen.has(id)) {
        seen.add(id);
        targets.push({
          id,
          name,
          kind: "rust_test",
          subtitle: "Rust test (sbrs test)",
        });
      }
    }
  }
  return targets;
}

async function discoverWorkspaceScenarios(workspaceDir: string): Promise<LocalTestTarget[]> {
  const candidates = [
    workspaceDir,
    path.join(workspaceDir, "scenarios"),
    path.join(workspaceDir, "tests", "scenarios"),
    path.join(workspaceDir, "examples"),
  ];
  const results: LocalTestTarget[] = [];
  const seenPaths = new Set<string>();

  for (const dir of candidates) {
    let entries: Dirent[];
    try {
      entries = await fs.readdir(dir, { withFileTypes: true });
    } catch {
      continue;
    }

    for (const entry of entries) {
      if (!entry.isFile() || !entry.name.endsWith(".json")) {
        continue;
      }
      const fullPath = path.join(dir, entry.name);
      if (seenPaths.has(fullPath)) {
        continue;
      }
      if (await isScenarioJsonFile(fullPath)) {
        seenPaths.add(fullPath);
        const rel = path.relative(workspaceDir, fullPath);
        results.push({
          id: `scenario:${rel}`,
          name: entry.name,
          kind: "scenario",
          filePath: fullPath,
          subtitle: `Scenario (${rel})`,
        });
      }
    }
  }

  return results.sort((a, b) => a.name.localeCompare(b.name));
}

async function isScenarioJsonFile(filePath: string): Promise<boolean> {
  try {
    const stat = await fs.stat(filePath);
    if (stat.size === 0 || stat.size > 512 * 1024) {
      return false;
    }
    const text = await fs.readFile(filePath, "utf8");
    const parsed = JSON.parse(text) as unknown;
    if (!parsed || typeof parsed !== "object" || Array.isArray(parsed)) {
      return false;
    }
    const obj = parsed as Record<string, unknown>;
    return Array.isArray(obj.steps);
  } catch {
    return false;
  }
}

export async function discoverLocalTargets(
  sbrsBin: string,
  workspaceDir: string,
): Promise<{ targets: LocalTestTarget[]; testListWarning?: string }> {
  const scenarios = await discoverWorkspaceScenarios(workspaceDir);

  try {
    const listResult = await runBinary(sbrsBin, ["test", "--list"], {
      cwd: workspaceDir,
      timeoutMs: 30_000,
    });
    const rustTests = parseTestListOutput(listResult.stdout);
    return { targets: [...scenarios, ...rustTests] };
  } catch (error) {
    if (error instanceof SbrsError && error.kind === "not_found") {
      throw error;
    }
    const warning =
      error instanceof SbrsError
        ? error.message
        : error instanceof Error
          ? error.message
          : "Could not list Cargo tests in workspace.";
    return {
      targets: scenarios,
      testListWarning: warning,
    };
  }
}

export function classifyArtifact(fileName: string): ArtifactCategory {
  const ext = path.extname(fileName).toLowerCase();
  if (ext === ".png" || ext === ".jpg" || ext === ".jpeg" || ext === ".webp") {
    return "screenshot";
  }
  if (ext === ".html" || ext === ".htm") {
    return "page_source";
  }
  if (ext === ".har") {
    return "har";
  }
  if (ext === ".json" || ext === ".jsonl") {
    return "json";
  }
  if (ext === ".log" || ext === ".txt" || ext === ".csv" || ext === ".xml") {
    return "console_log";
  }
  if (ext === ".mp4" || ext === ".webm" || ext === ".gif") {
    return "video";
  }
  return "other";
}

export async function scanLatestLogs(workspaceDir: string): Promise<{
  logsDir: string;
  exists: boolean;
  artifacts: LogArtifact[];
}> {
  const logsDir = path.join(workspaceDir, "latest_logs");
  try {
    const stat = await fs.stat(logsDir);
    if (!stat.isDirectory()) {
      return { logsDir, exists: false, artifacts: [] };
    }
  } catch {
    return { logsDir, exists: false, artifacts: [] };
  }

  const artifacts: LogArtifact[] = [];
  const maxEntries = 500;
  const maxDepth = 4;

  const walk = async (dir: string, depth: number): Promise<void> => {
    if (depth > maxDepth || artifacts.length >= maxEntries) {
      return;
    }
    let entries: Dirent[];
    try {
      entries = await fs.readdir(dir, { withFileTypes: true });
    } catch {
      return;
    }
    for (const entry of entries) {
      if (artifacts.length >= maxEntries) {
        return;
      }
      if (entry.name.startsWith(".")) {
        continue;
      }
      const fullPath = path.join(dir, entry.name);
      if (entry.isDirectory()) {
        await walk(fullPath, depth + 1);
      } else if (entry.isFile()) {
        try {
          const stat = await fs.stat(fullPath);
          const relativePath = path.relative(logsDir, fullPath);
          const segments = relativePath.split(path.sep);
          const testCase = segments.length > 1 && segments[0] ? segments[0] : "latest_logs";
          artifacts.push({
            id: relativePath,
            fileName: entry.name,
            relativePath,
            path: fullPath,
            testCase,
            category: classifyArtifact(entry.name),
            sizeBytes: stat.size,
            modifiedAtMs: stat.mtimeMs,
          });
        } catch {
          // Skip files removed concurrently during scan.
        }
      }
    }
  };

  await walk(logsDir, 0);
  artifacts.sort((a, b) => b.modifiedAtMs - a.modifiedAtMs);
  return { logsDir, exists: true, artifacts };
}

export async function readArtifactPreview(artifact: LogArtifact): Promise<string | undefined> {
  if (
    artifact.category === "screenshot" ||
    artifact.category === "video" ||
    artifact.category === "other"
  ) {
    return undefined;
  }
  try {
    const handle = await fs.open(artifact.path, "r");
    try {
      const length = Math.min(artifact.sizeBytes, MAX_PREVIEW_BYTES);
      const buffer = Buffer.alloc(length);
      const { bytesRead } = await handle.read(buffer, 0, length, 0);
      const text = buffer.subarray(0, bytesRead).toString("utf8");
      const truncated = artifact.sizeBytes > MAX_PREVIEW_BYTES ? "\n... (truncated at 64 KiB)" : "";
      return `${text}${truncated}`;
    } finally {
      await handle.close();
    }
  } catch {
    return undefined;
  }
}

export function formatBytes(bytes: number): string {
  if (bytes < 1024) {
    return `${bytes} B`;
  }
  if (bytes < 1024 * 1024) {
    return `${(bytes / 1024).toFixed(1)} KiB`;
  }
  return `${(bytes / (1024 * 1024)).toFixed(1)} MiB`;
}

export function parsePluginListOutput(stdout: string): PluginSummary[] {
  const plugins: PluginSummary[] = [];
  let inInstalledSection = false;

  for (const rawLine of stdout.split(/\r?\n/)) {
    const line = rawLine.trimEnd();
    const trimmed = line.trim();
    if (!trimmed) {
      continue;
    }
    if (trimmed.startsWith("Installed plugins (")) {
      inInstalledSection = true;
      continue;
    }
    if (
      trimmed.startsWith("NAME ") ||
      trimmed.startsWith("Turn one on with") ||
      trimmed.startsWith("Plugins enabled but not in this build:") ||
      trimmed.startsWith("No plugins:")
    ) {
      continue;
    }

    const columns = trimmed.split(/\s{2,}/);
    if (!inInstalledSection && columns.length >= 4) {
      const [name, category, enabledText, ...summaryParts] = columns;
      if (!name || !category || !enabledText) {
        continue;
      }
      plugins.push({
        name,
        source: "built-in",
        sourceLabel: "built-in",
        category,
        enabled: enabledText.toLowerCase() === "yes",
        installed: true,
        summary: summaryParts.join("  "),
        capabilities: [],
      });
    } else if (inInstalledSection && columns.length >= 4) {
      const [name, version, enabledText, ...summaryParts] = columns;
      if (!name || !version || !enabledText) {
        continue;
      }
      plugins.push({
        name,
        source: "installed",
        sourceLabel: "installed",
        category: "user",
        version,
        enabled: enabledText.toLowerCase() === "yes",
        installed: true,
        summary: summaryParts.join("  "),
        capabilities: [],
      });
    }
  }

  return plugins;
}

export function parsePluginSearchOutput(stdout: string): PluginSummary[] {
  const results: PluginSummary[] = [];

  for (const rawLine of stdout.split(/\r?\n/)) {
    const trimmed = rawLine.trim();
    if (!trimmed || trimmed.startsWith("NAME ") || trimmed.startsWith("No matching plugins")) {
      continue;
    }
    const columns = trimmed.split(/\s{2,}/);
    if (columns.length < 4) {
      continue;
    }
    const [name, sourceLabel, installedText, ...summaryParts] = columns;
    if (!name || !sourceLabel || !installedText) {
      continue;
    }
    const isBuiltIn = sourceLabel.startsWith("built-in");
    const installed = isBuiltIn || installedText.toLowerCase() === "yes";
    const categoryMatch = /\(([^)]+)\)/.exec(sourceLabel);
    results.push({
      name,
      source: isBuiltIn ? "built-in" : installed ? "installed" : "catalog",
      sourceLabel,
      category: categoryMatch?.[1] ?? "community",
      enabled: false,
      installed,
      summary: summaryParts.join("  "),
      capabilities: [],
    });
  }

  return results;
}

interface RawAuditCapability {
  name?: string;
  risk?: string;
  enforced?: boolean;
  requires_operator?: boolean;
  optional?: boolean;
}

interface RawAuditBuiltin {
  name?: string;
  category?: string;
  enabled?: boolean;
  highest_risk?: string;
  capabilities?: RawAuditCapability[];
}

interface RawAuditInstalled {
  name?: string;
  version?: string;
  enabled?: boolean;
}

export function parsePluginAuditJson(stdout: string): {
  builtinByName: Map<
    string,
    { enabled: boolean; highestRisk?: string; capabilities: PluginCapability[] }
  >;
  installedByName: Map<string, { version?: string; enabled: boolean }>;
} {
  const builtinByName = new Map<
    string,
    { enabled: boolean; highestRisk?: string; capabilities: PluginCapability[] }
  >();
  const installedByName = new Map<string, { version?: string; enabled: boolean }>();

  try {
    const parsed = JSON.parse(stdout) as {
      builtin?: RawAuditBuiltin[];
      installed?: RawAuditInstalled[];
    };
    if (Array.isArray(parsed.builtin)) {
      for (const item of parsed.builtin) {
        if (!item.name) {
          continue;
        }
        const caps: PluginCapability[] = Array.isArray(item.capabilities)
          ? item.capabilities
              .filter((c): c is RawAuditCapability & { name: string } => typeof c.name === "string")
              .map((c) => ({
                name: c.name,
                risk: c.risk ?? "unknown",
                enforced: Boolean(c.enforced),
                requiresOperator: Boolean(c.requires_operator),
                optional: Boolean(c.optional),
              }))
          : [];
        builtinByName.set(item.name, {
          enabled: Boolean(item.enabled),
          highestRisk: item.highest_risk,
          capabilities: caps,
        });
      }
    }
    if (Array.isArray(parsed.installed)) {
      for (const item of parsed.installed) {
        if (!item.name) {
          continue;
        }
        installedByName.set(item.name, {
          version: item.version,
          enabled: Boolean(item.enabled),
        });
      }
    }
  } catch {
    // Audit JSON is supplemental; ignore parse errors and rely on `sbrs plugin list`.
  }

  return { builtinByName, installedByName };
}

export async function loadAllPlugins(sbrsBin: string, workspaceDir: string): Promise<PluginSummary[]> {
  const listResult = await runBinary(sbrsBin, ["plugin", "list"], { cwd: workspaceDir });
  const listed = parsePluginListOutput(listResult.stdout);

  const [searchResult, auditResult] = await Promise.allSettled([
    runBinary(sbrsBin, ["plugin", "search"], { cwd: workspaceDir }),
    runBinary(sbrsBin, ["plugin", "audit", "--all", "--json"], { cwd: workspaceDir }),
  ]);

  const auditData =
    auditResult.status === "fulfilled"
      ? parsePluginAuditJson(auditResult.value.stdout)
      : { builtinByName: new Map(), installedByName: new Map() };

  const byKey = new Map<string, PluginSummary>();
  for (const plugin of listed) {
    const key = `${plugin.source}:${plugin.name}`;
    const builtinAudit = plugin.source === "built-in" ? auditData.builtinByName.get(plugin.name) : undefined;
    const installedAudit =
      plugin.source === "installed" ? auditData.installedByName.get(plugin.name) : undefined;
    byKey.set(key, {
      ...plugin,
      enabled: builtinAudit?.enabled ?? installedAudit?.enabled ?? plugin.enabled,
      version: installedAudit?.version ?? plugin.version,
      highestRisk: builtinAudit?.highestRisk,
      capabilities: builtinAudit?.capabilities ?? [],
    });
  }

  if (searchResult.status === "fulfilled") {
    const searched = parsePluginSearchOutput(searchResult.value.stdout);
    for (const hit of searched) {
      const existingBuiltIn = byKey.get(`built-in:${hit.name}`);
      const existingInstalled = byKey.get(`installed:${hit.name}`);
      if (existingBuiltIn || existingInstalled) {
        continue;
      }
      byKey.set(`catalog:${hit.name}`, hit);
    }
  }

  return [...byKey.values()];
}

export function parseMcpClientsOutput(stdout: string): McpClientStatus[] {
  const clients: McpClientStatus[] = [];
  let current: McpClientStatus | undefined;

  for (const rawLine of stdout.split(/\r?\n/)) {
    if (!rawLine.trim()) {
      continue;
    }
    if (!rawLine.startsWith(" ")) {
      const match = /^(\S+)\s{2,}(.+)$/.exec(rawLine.trim());
      if (match?.[1] && match[2]) {
        current = {
          id: match[1],
          title: match[2].trim(),
          configFound: false,
          projectFound: false,
          writes: "",
          registered: "",
          docsUrl: "",
        };
        clients.push(current);
      }
      continue;
    }
    if (!current) {
      continue;
    }
    const fieldMatch = /^\s{2}(\w+)\s+(.+)$/.exec(rawLine);
    if (!fieldMatch?.[1] || !fieldMatch[2]) {
      continue;
    }
    const [, key, value] = fieldMatch;
    const trimmedVal = value.trim();
    if (key === "config") {
      if (trimmedVal !== "not supported on this system") {
        current.configFound = trimmedVal.endsWith("(found)");
        current.configPath = trimmedVal.replace(/\s+\((found|not found)\)$/, "");
      }
    } else if (key === "project") {
      if (trimmedVal !== "none") {
        current.projectFound = trimmedVal.endsWith("(found)");
        current.projectPath = trimmedVal.replace(/\s+\((found|not found)\)$/, "");
      }
    } else if (key === "program") {
      current.program = trimmedVal;
    } else if (key === "writes") {
      current.writes = trimmedVal;
    } else if (key === "registered") {
      current.registered = trimmedVal;
    } else if (key === "docs") {
      current.docsUrl = trimmedVal;
    }
  }

  return clients;
}

export function buildMcpClientConfigJson(params: {
  clientId: McpConfigTemplateClientId;
  sbrsMcpBin: string;
  serverProfile: McpServerProfile;
  outputDir: string;
}): string {
  const typedStdio = params.clientId === "cursor" || params.clientId === "claude";
  const makeEntry = (args: string[]): Record<string, unknown> => {
    const entry: Record<string, unknown> = {};
    if (typedStdio) {
      entry.type = "stdio";
    }
    entry.command = params.sbrsMcpBin;
    entry.args = args;
    entry.env = {
      SB_MCP_OUTPUT_DIR: params.outputDir,
    };
    return entry;
  };

  const servers: Record<string, unknown> = {};
  if (params.serverProfile === "dev") {
    servers["seleniumbase-dev"] = makeEntry(["--server", "dev"]);
  } else {
    servers.seleniumbase = makeEntry(["--server", params.serverProfile]);
    servers["seleniumbase-dev"] = makeEntry(["--server", "dev"]);
  }

  return `${JSON.stringify({ mcpServers: servers }, null, 2)}\n`;
}

export function probeLocalMcpHttp(listenAddr = DEFAULT_MCP_HTTP_LISTEN): Promise<McpHttpProbe> {
  const endpointUrl = `http://${listenAddr}/mcp`;
  return new Promise((resolve) => {
    const [host, portText] = listenAddr.split(":");
    const port = Number.parseInt(portText ?? "8931", 10);
    const req = http.request(
      {
        host: host || "127.0.0.1",
        port: Number.isNaN(port) ? 8931 : port,
        path: "/mcp",
        method: "GET",
        timeout: 1_500,
      },
      (res) => {
        res.resume();
        resolve({
          listenAddr,
          endpointUrl,
          reachable: true,
          statusCode: res.statusCode,
          detail: `Listening on ${endpointUrl} (HTTP ${res.statusCode ?? 200})`,
        });
      },
    );
    req.on("timeout", () => {
      req.destroy();
      resolve({
        listenAddr,
        endpointUrl,
        reachable: false,
        detail: `No response from ${endpointUrl} (timed out)`,
      });
    });
    req.on("error", () => {
      resolve({
        listenAddr,
        endpointUrl,
        reachable: false,
        detail: `Not listening on ${endpointUrl}`,
      });
    });
    req.end();
  });
}

export function startLocalMcpHttpServer(
  sbrsMcpBin: string,
  profile: McpServerProfile,
  listenAddr = DEFAULT_MCP_HTTP_LISTEN,
  cwd?: string,
): Promise<{ pid: number; endpointUrl: string; logLine: string }> {
  const validatedBinary = validateBinaryPath(sbrsMcpBin);
  const args = ["--server", profile, "--listen", listenAddr];

  return new Promise((resolve, reject) => {
    const child = spawn(validatedBinary, args, {
      cwd,
      env: buildChildEnv(),
      detached: true,
      shell: false,
      stdio: ["ignore", "pipe", "pipe"],
      windowsHide: true,
    });

    let settled = false;
    let stderrBuf = "";

    const finish = (logLine: string): void => {
      if (settled) {
        return;
      }
      settled = true;
      clearTimeout(timer);
      child.stdout?.destroy();
      child.stderr?.destroy();
      child.unref();
      resolve({
        pid: child.pid ?? 0,
        endpointUrl: `http://${listenAddr}/mcp`,
        logLine,
      });
    };

    const fail = (err: SbrsError): void => {
      if (settled) {
        return;
      }
      settled = true;
      clearTimeout(timer);
      reject(err);
    };

    child.stderr?.on("data", (chunk: Buffer) => {
      stderrBuf += chunk.toString("utf8");
      const clean = stripAnsi(stderrBuf);
      if (clean.includes("listening on http://")) {
        finish(firstDiagnosticLine(clean) || `Listening on http://${listenAddr}/mcp`);
      }
    });

    child.once("error", (err: NodeJS.ErrnoException) => {
      fail(
        new SbrsError({
          kind: err.code === "ENOENT" ? "not_found" : "io",
          title:
            err.code === "ENOENT"
              ? `Executable not found: ${validatedBinary}`
              : "Failed to start sbrs-mcp",
          message: err.message,
          remediation: "Set sbrs-mcp binary path in Raycast Extension Preferences.",
          command: validatedBinary,
          args,
        }),
      );
    });

    child.once("exit", (code) => {
      if (settled) {
        return;
      }
      const cleanErr = stripAnsi(stderrBuf).trim();
      fail(
        new SbrsError({
          kind: "exit_error",
          title: `sbrs-mcp exited with status ${code ?? 1}`,
          message: firstDiagnosticLine(cleanErr) || "MCP HTTP server stopped before listening.",
          remediation: "Check whether port 8931 is already in use.",
          command: validatedBinary,
          args,
          exitCode: code,
          stderr: cleanErr,
        }),
      );
    });

    const timer = setTimeout(() => {
      finish(firstDiagnosticLine(stripAnsi(stderrBuf)) || `Started on http://${listenAddr}/mcp`);
    }, 2_500);
  });
}

function firstDiagnosticLine(text: string): string {
  for (const line of text.split(/\r?\n/)) {
    const trimmed = line.trim();
    if (trimmed) {
      return trimmed;
    }
  }
  return "";
}

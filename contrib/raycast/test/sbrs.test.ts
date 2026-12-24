import * as assert from "node:assert/strict";
import * as fs from "node:fs/promises";
import * as os from "node:os";
import * as path from "node:path";
import { describe, it } from "node:test";
import {
  buildDevtoolsCommand,
  buildMcpClientConfigJson,
  classifyArtifact,
  formatBytes,
  formatCommandPreview,
  parseDevtoolsJsonLine,
  parseMcpClientsOutput,
  parsePluginAuditJson,
  parsePluginListOutput,
  parsePluginSearchOutput,
  parseTestListOutput,
  resolveBinaryPaths,
  resolveProxyAddress,
  scanLatestLogs,
  SbrsError,
  stripAnsi,
  validateOptionalUrl,
  validatePluginName,
  validatePort,
  validateTestFilter,
} from "../src/lib/sbrs.ts";

describe("input validation and command builders", () => {
  it("builds devtools args for Chromium and Firefox without shell strings", () => {
    const chrome = buildDevtoolsCommand({
      browser: "chrome",
      url: "https://example.com/login",
      proxyPreset: "burp",
      visibility: "visible",
      port: "9222",
    });
    assert.equal(chrome.mode, "devtools");
    assert.deepEqual(chrome.args, [
      "--browser",
      "chrome",
      "--headed",
      "--proxy",
      "http://127.0.0.1:8080",
      "--start-page",
      "https://example.com/login",
      "devtools",
      "--port",
      "9222",
      "--json",
    ]);

    const firefox = buildDevtoolsCommand({
      browser: "firefox",
      url: "",
      proxyPreset: "none",
      visibility: "headless",
      port: "0",
    });
    assert.equal(firefox.mode, "devtools");
    assert.deepEqual(firefox.args, [
      "--browser",
      "firefox",
      "--headless",
      "devtools",
      "--port",
      "0",
      "--json",
    ]);
  });

  it("routes Safari to sbrs open instead of unsupported devtools", () => {
    const safari = buildDevtoolsCommand({
      browser: "safari",
      url: "example.com",
      proxyPreset: "none",
      visibility: "visible",
      port: "9222",
    });
    assert.equal(safari.mode, "open");
    assert.deepEqual(safari.args, [
      "--browser",
      "safari",
      "--headed",
      "open",
      "https://example.com/",
    ]);
  });

  it("rejects shell metacharacters, invalid URL schemes, ports, and filters", () => {
    assert.throws(() => validateOptionalUrl("javascript:alert(1)"), SbrsError);
    assert.throws(() => validateOptionalUrl("https://a.com; rm -rf /"), SbrsError);
    assert.throws(() => validatePort("70000"), SbrsError);
    assert.throws(() => validatePort("9222;id"), SbrsError);
    assert.throws(() => resolveProxyAddress("custom", "127.0.0.1:8080;id"), SbrsError);
    assert.throws(() => validatePluginName("../evil"), SbrsError);
    assert.throws(() => validateTestFilter("--help"), SbrsError);
    assert.equal(resolveProxyAddress("custom", "socks5://127.0.0.1:9050"), "socks5://127.0.0.1:9050");
    assert.equal(resolveProxyAddress("custom", "127.0.0.1:8888"), "127.0.0.1:8888");
    assert.equal(resolveProxyAddress("charles"), "http://127.0.0.1:8888");
    assert.equal(resolveProxyAddress("proxyman"), "http://127.0.0.1:9090");

    const charlesCmd = buildDevtoolsCommand({
      browser: "chrome",
      proxyPreset: "charles",
      visibility: "visible",
      port: "9222",
    });
    assert.ok(charlesCmd.args.includes("--proxy"));
    assert.ok(charlesCmd.args.includes("http://127.0.0.1:8888"));

    const proxymanCmd = buildDevtoolsCommand({
      browser: "chrome",
      proxyPreset: "proxyman",
      visibility: "headless",
      port: "9222",
    });
    assert.ok(proxymanCmd.args.includes("--proxy"));
    assert.ok(proxymanCmd.args.includes("http://127.0.0.1:9090"));
  });

  it("resolves sibling sbrs-mcp binary when sbrsPath is absolute", () => {
    const resolved = resolveBinaryPaths({ sbrsPath: "/opt/homebrew/bin/sbrs" });
    assert.equal(resolved.sbrsBin, "/opt/homebrew/bin/sbrs");
    assert.equal(resolved.sbrsMcpBin, "/opt/homebrew/bin/sbrs-mcp");
  });

  it("quotes arguments with spaces in display previews", () => {
    const preview = formatCommandPreview("sbrs", ["test", "checkout flow"]);
    assert.equal(preview, 'sbrs test "checkout flow"');
  });
});

describe("CLI output parsers", () => {
  it("strips ANSI escape codes cleanly", () => {
    assert.equal(stripAnsi("\u001b[32mhello\u001b[0m"), "hello");
  });

  it("parses sbrs test --list output", () => {
    const sample = [
      "running 2 tests",
      "smoke::login_page: test",
      "checkout::submit_order: test",
      "2 tests, 0 benchmarks",
    ].join("\n");
    const parsed = parseTestListOutput(sample);
    assert.equal(parsed.length, 2);
    assert.equal(parsed[0]?.name, "smoke::login_page");
    assert.equal(parsed[1]?.name, "checkout::submit_order");
  });

  it("parses sbrs plugin list, search, and audit JSON outputs", () => {
    const listOut = [
      "NAME             CATEGORY     ENABLED  SUMMARY",
      "shield           privacy      yes      Privacy hardening",
      "crawler          testing      no       Crawls a site",
      "",
      "Installed plugins (/tmp/plugins):",
      "  owasp          0.1.0        yes      Security header checks (local)",
      "",
      "Turn one on with --plugin NAME.",
    ].join("\n");
    const listed = parsePluginListOutput(listOut);
    assert.equal(listed.length, 3);
    assert.equal(listed[0]?.source, "built-in");
    assert.equal(listed[0]?.enabled, true);
    assert.equal(listed[2]?.source, "installed");
    assert.equal(listed[2]?.name, "owasp");

    const searchOut = [
      "NAME                  SOURCE                  INSTALLED  SUMMARY",
      "shield                built-in (privacy)      no         Privacy hardening.",
      "ocr                   community (community)   no         On-device OCR.",
    ].join("\n");
    const searched = parsePluginSearchOutput(searchOut);
    assert.equal(searched.length, 2);
    assert.equal(searched[1]?.source, "catalog");

    const audit = parsePluginAuditJson(
      JSON.stringify({
        builtin: [
          {
            name: "shield",
            enabled: true,
            highest_risk: "high",
            capabilities: [
              {
                name: "launch.network",
                risk: "high",
                enforced: true,
                requires_operator: false,
                optional: false,
              },
            ],
          },
        ],
        installed: [{ name: "owasp", version: "0.1.0", enabled: true }],
      }),
    );
    assert.equal(audit.builtinByName.get("shield")?.highestRisk, "high");
    assert.equal(audit.builtinByName.get("shield")?.capabilities.length, 1);
    assert.equal(audit.installedByName.get("owasp")?.version, "0.1.0");
  });

  it("parses sbrs devtools --json output including Firefox BiDi ws_endpoint", () => {
    const bidi = parseDevtoolsJsonLine(
      JSON.stringify({
        browser: "Firefox",
        protocol: "webdriver-bidi",
        port: 9222,
        http_endpoint: "http://127.0.0.1:9222",
        ws_endpoint: "ws://127.0.0.1:9222/session",
      }),
    );
    assert.equal(bidi?.browserName, "Firefox");
    assert.equal(bidi?.httpEndpoint, "http://127.0.0.1:9222");
    assert.equal(bidi?.wsEndpoint, "ws://127.0.0.1:9222/session");

    const cdp = parseDevtoolsJsonLine(
      JSON.stringify({
        browser: "Google Chrome",
        http_url: "http://127.0.0.1:9222",
        websocket_url: "ws://127.0.0.1:9222/devtools/browser/abc",
      }),
    );
    assert.equal(cdp?.browserName, "Google Chrome");
    assert.equal(cdp?.httpEndpoint, "http://127.0.0.1:9222");
    assert.equal(cdp?.wsEndpoint, "ws://127.0.0.1:9222/devtools/browser/abc");
  });

  it("parses sbrs-mcp clients output and builds MCP config JSON", () => {
    const sample = [
      "raycast  Raycast",
      "  config      /Users/dev/.config/raycast/mcp-config.json (not found)",
      "  project     none",
      "  writes      JSON, key mcpServers",
      "  registered  user: none",
      "  docs        https://manual.raycast.com/model-context-protocol",
      "cursor  Cursor",
      "  config      /Users/dev/.cursor/mcp.json (found)",
      "  project     /repo/.cursor/mcp.json (not found)",
      "  writes      JSON, key mcpServers (type stdio)",
      "  registered  user: seleniumbase, seleniumbase-dev; project: none",
      "  docs        https://cursor.com/docs/context/mcp",
    ].join("\n");

    const clients = parseMcpClientsOutput(sample);
    assert.equal(clients.length, 2);
    assert.equal(clients[0]?.id, "raycast");
    assert.equal(clients[0]?.configFound, false);
    assert.equal(clients[1]?.id, "cursor");
    assert.equal(clients[1]?.configFound, true);

    const raycastJson = JSON.parse(
      buildMcpClientConfigJson({
        clientId: "raycast",
        sbrsMcpBin: "/opt/homebrew/bin/sbrs-mcp",
        serverProfile: "cdp",
        outputDir: "/tmp/sbrs-mcp",
      }),
    ) as { mcpServers: Record<string, { command: string; type?: string; args: string[] }> };
    assert.equal(raycastJson.mcpServers.seleniumbase?.command, "/opt/homebrew/bin/sbrs-mcp");
    assert.equal(raycastJson.mcpServers.seleniumbase?.type, undefined);
    assert.deepEqual(raycastJson.mcpServers.seleniumbase?.args, ["--server", "cdp"]);

    const cursorJson = JSON.parse(
      buildMcpClientConfigJson({
        clientId: "cursor",
        sbrsMcpBin: "/opt/homebrew/bin/sbrs-mcp",
        serverProfile: "dev",
        outputDir: "/tmp/sbrs-mcp",
      }),
    ) as { mcpServers: Record<string, { type?: string }> };
    assert.equal(cursorJson.mcpServers["seleniumbase-dev"]?.type, "stdio");
    assert.equal(cursorJson.mcpServers.seleniumbase, undefined);
  });
});

describe("latest_logs scanner", () => {
  it("classifies and scans failure artifacts in latest_logs", async () => {
    const tmp = await fs.mkdtemp(path.join(os.tmpdir(), "sbrs-raycast-logs-"));
    try {
      const testDir = path.join(tmp, "latest_logs", "login_test");
      await fs.mkdir(testDir, { recursive: true });
      await fs.writeFile(path.join(testDir, "screenshot.png"), Buffer.from([137, 80, 78, 71]));
      await fs.writeFile(path.join(testDir, "page_source.html"), "<html></html>");
      await fs.writeFile(path.join(testDir, "network.har"), '{"log":{"entries":[]}}');

      const scan = await scanLatestLogs(tmp);
      assert.equal(scan.exists, true);
      assert.equal(scan.artifacts.length, 3);
      assert.equal(classifyArtifact("screenshot.png"), "screenshot");
      assert.equal(classifyArtifact("page_source.html"), "page_source");
      assert.equal(classifyArtifact("network.har"), "har");
      assert.equal(formatBytes(1536), "1.5 KiB");
    } finally {
      await fs.rm(tmp, { recursive: true, force: true });
    }
  });
});

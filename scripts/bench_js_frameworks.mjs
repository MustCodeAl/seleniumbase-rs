#!/usr/bin/env node
/**
 * Benchmark JavaScript browser automation frameworks on the shared local fixture.
 *
 * Covers:
 *   - JavaScript Playwright (`playwright-core` / `playwright`)
 *   - JavaScript Puppeteer (`puppeteer-core` / `puppeteer`)
 *   - JavaScript Selenium WebDriver (`selenium-webdriver`)
 *
 * Designed to run on Node LTS (pinned in `mise.toml`) in GitLab CI (`bench` job)
 * and locally against the exact same 6-line local HTML fixture, run counts, and
 * Chromium binary as the Rust and Python harnesses.
 */

import { execFileSync } from "node:child_process";
import fs from "node:fs";
import http from "node:http";
import { createRequire } from "node:module";
import os from "node:os";
import path from "node:path";
import process from "node:process";

const require = createRequire(import.meta.url);

const FIXTURE = [
  "<!doctype html><html><head><title>Bench</title></head><body>",
  '<h1 id="title">Bench page</h1>',
  '<p id="para">some text to read</p>',
  '<button id="btn" onclick="window.__clicks=(window.__clicks||0)+1">Go</button>',
  '<input id="field">',
  '<div style="height:3000px"></div>',
  "</body></html>",
].join("\n");

const RUN_COUNTS = {
  launch_first_page: 5,
  evaluate: 500,
  locator_count: 500,
  read_text: 300,
  click: 300,
  fill: 300,
  screenshot: 30,
  goto: 50,
};

const ALL_ENGINES = ["playwright", "puppeteer", "selenium"];

function parseArgs(argv) {
  let jsonOut = null;
  const engines = [];
  for (let i = 0; i < argv.length; i += 1) {
    const arg = argv[i];
    if (arg === "--json-out" && i + 1 < argv.length) {
      jsonOut = argv[i + 1];
      i += 1;
    } else if (arg.startsWith("--json-out=")) {
      jsonOut = arg.slice("--json-out=".length);
    } else if (arg === "--engines") {
      while (i + 1 < argv.length && !argv[i + 1].startsWith("--")) {
        engines.push(argv[i + 1]);
        i += 1;
      }
    }
  }
  return {
    jsonOut,
    engines: engines.length > 0 ? engines : ALL_ENGINES,
  };
}

function serveFixture() {
  const payload = Buffer.from(FIXTURE, "utf8");
  const server = http.createServer((_req, res) => {
    res.writeHead(200, {
      "Content-Type": "text/html",
      "Content-Length": payload.length,
      Connection: "close",
    });
    res.end(payload);
  });
  return new Promise((resolve, reject) => {
    server.on("error", reject);
    server.listen(0, "127.0.0.1", () => {
      const address = server.address();
      if (!address || typeof address === "string") {
        reject(new Error("failed to resolve loopback server address"));
        return;
      }
      resolve({ server, url: `http://127.0.0.1:${address.port}/` });
    });
  });
}

function whichExecutable(candidates) {
  for (const name of candidates) {
    try {
      const resolved = execFileSync("which", [name], { encoding: "utf8" }).trim();
      if (resolved) return resolved;
    } catch {
      // Candidate not found on PATH.
    }
  }
  return null;
}

function findChromeBinary() {
  const envBin = process.env.CHROME_BIN || process.env.CHROMIUM_BIN;
  if (envBin && fs.existsSync(envBin)) return envBin;
  return whichExecutable([
    "chromium",
    "chromium-browser",
    "google-chrome",
    "google-chrome-stable",
  ]);
}

function findChromedriverBinary() {
  const envDriver = process.env.CHROMEDRIVER_BIN;
  if (envDriver && fs.existsSync(envDriver)) return envDriver;
  return whichExecutable(["chromedriver", "chromium-driver"]);
}

function currentRssMib() {
  return process.memoryUsage().rss / (1024 * 1024);
}

function formatMs(ms) {
  return ms >= 10 ? `${ms.toFixed(1)} ms` : `${ms.toFixed(2)} ms`;
}

function percentile(sortedMs, fraction) {
  const index = Math.round((sortedMs.length - 1) * fraction);
  return sortedMs[index];
}

function median(sortedMs) {
  const mid = Math.floor(sortedMs.length / 2);
  if (sortedMs.length % 2 === 1) return sortedMs[mid];
  return (sortedMs[mid - 1] + sortedMs[mid]) / 2;
}

function summarizeMs(samplesMs) {
  const ordered = [...samplesMs].sort((a, b) => a - b);
  return {
    runs: ordered.length,
    median_ms: Number(median(ordered).toFixed(3)),
    p95_ms: Number(percentile(ordered, 0.95).toFixed(3)),
    min_ms: Number(ordered[0].toFixed(3)),
  };
}

function printRow(label, samplesMs) {
  const stats = summarizeMs(samplesMs);
  console.log(
    `| ${label} | ${stats.runs} | ${formatMs(stats.median_ms)} | ${formatMs(stats.p95_ms)} | ${formatMs(stats.min_ms)} |`,
  );
  return stats;
}

async function bench(label, runs, fn, warmup = 10) {
  for (let i = 0; i < warmup; i += 1) {
    await fn();
  }
  const samplesMs = [];
  for (let i = 0; i < runs; i += 1) {
    const start = process.hrtime.bigint();
    await fn();
    const elapsedNs = process.hrtime.bigint() - start;
    samplesMs.push(Number(elapsedNs) / 1e6);
  }
  return printRow(label, samplesMs);
}

function tryRequire(names) {
  for (const name of names) {
    try {
      const mod = require(name);
      let version = "unknown";
      try {
        const pkgPath = require.resolve(`${name}/package.json`);
        version = JSON.parse(fs.readFileSync(pkgPath, "utf8")).version || "unknown";
      } catch {
        // Package version lookup failed; keep unknown.
      }
      return { name, mod, version };
    } catch {
      // Try next candidate package name.
    }
  }
  return null;
}

function skippedEntry(id, label, framework, protocol, reason) {
  return {
    id,
    label,
    language: "javascript",
    framework,
    framework_version: "unavailable",
    runtime_version: process.version.replace(/^v/, ""),
    protocol,
    status: "skipped",
    skip_reason: reason,
    notes: [],
    operations: {},
    rss_mib: {},
  };
}

function chromiumArgs() {
  return process.env.CI ? ["--no-sandbox", "--disable-dev-shm-usage"] : [];
}

async function benchPlaywright(url, binary) {
  const pkg = tryRequire(["playwright-core", "playwright"]);
  console.log("## JavaScript Playwright (Node.js)\n");
  if (!pkg) {
    console.log("Skipped: neither `playwright-core` nor `playwright` is installed.\n");
    return skippedEntry(
      "js_playwright",
      "JS Playwright",
      "playwright",
      "playwright",
      "playwright-core / playwright not installed",
    );
  }
  if (!binary) {
    console.log("Skipped: Chromium binary not found.\n");
    return skippedEntry(
      "js_playwright",
      "JS Playwright",
      pkg.name,
      "playwright",
      "Chromium binary not found",
    );
  }

  console.log("| Operation | Runs | Median | p95 | Fastest |");
  console.log("| --- | ---: | ---: | ---: | ---: |");

  const launchOpts = {
    headless: true,
    executablePath: binary,
    args: chromiumArgs(),
  };

  const ops = {};
  const startups = [];
  for (let i = 0; i < RUN_COUNTS.launch_first_page; i += 1) {
    const start = process.hrtime.bigint();
    const browser = await pkg.mod.chromium.launch(launchOpts);
    const page = await browser.newPage();
    await page.goto(url);
    startups.push(Number(process.hrtime.bigint() - start) / 1e6);
    await browser.close();
  }
  ops.launch_first_page = printRow("Launch + first page loaded", startups);

  const rssBefore = currentRssMib();
  const browser = await pkg.mod.chromium.launch(launchOpts);
  let rssAfter = rssBefore;
  let rssEnd = rssBefore;
  try {
    const page = await browser.newPage();
    await page.goto(url);
    rssAfter = currentRssMib();

    ops.evaluate = await bench("Evaluate `1 + 1`", RUN_COUNTS.evaluate, () =>
      page.evaluate("1 + 1"),
    );
    ops.locator_count = await bench("Locator count (`#btn`)", RUN_COUNTS.locator_count, () =>
      page.locator("#btn").count(),
    );
    ops.read_text = await bench("Read element text (`#para`)", RUN_COUNTS.read_text, () =>
      page.locator("#para").innerText(),
    );
    ops.click = await bench("Click a button (`#btn`)", RUN_COUNTS.click, () =>
      page.locator("#btn").click(),
    );
    ops.fill = await bench("Fill a field (`#field`, 11 chars)", RUN_COUNTS.fill, () =>
      page.locator("#field").fill("hello world"),
    );
    ops.screenshot = await bench("Viewport screenshot (PNG)", RUN_COUNTS.screenshot, () =>
      page.screenshot(),
    );
    ops.goto = await bench("`goto` a local page", RUN_COUNTS.goto, () => page.goto(url));
    rssEnd = currentRssMib();
  } finally {
    await browser.close();
  }

  console.log();
  console.log(
    `Node driving-process RSS (Playwright): ${rssBefore.toFixed(1)} MiB (before) -> ${rssAfter.toFixed(1)} MiB (1 browser) -> ${rssEnd.toFixed(1)} MiB (after ops)\n`,
  );

  return {
    id: "js_playwright",
    label: "JS Playwright",
    language: "javascript",
    framework: pkg.name,
    framework_version: pkg.version,
    runtime_version: process.version.replace(/^v/, ""),
    protocol: "playwright",
    status: "ok",
    notes: [],
    operations: ops,
    rss_mib: {
      before: Number(rssBefore.toFixed(1)),
      one_browser: Number(rssAfter.toFixed(1)),
      after_ops: Number(rssEnd.toFixed(1)),
    },
  };
}

async function benchPuppeteer(url, binary) {
  const pkg = tryRequire(["puppeteer-core", "puppeteer"]);
  console.log("## JavaScript Puppeteer (Node.js)\n");
  if (!pkg) {
    console.log("Skipped: neither `puppeteer-core` nor `puppeteer` is installed.\n");
    return skippedEntry(
      "js_puppeteer",
      "JS Puppeteer",
      "puppeteer",
      "cdp",
      "puppeteer-core / puppeteer not installed",
    );
  }
  if (!binary) {
    console.log("Skipped: Chromium binary not found.\n");
    return skippedEntry(
      "js_puppeteer",
      "JS Puppeteer",
      pkg.name,
      "cdp",
      "Chromium binary not found",
    );
  }

  console.log("| Operation | Runs | Median | p95 | Fastest |");
  console.log("| --- | ---: | ---: | ---: | ---: |");

  const launchOpts = {
    headless: true,
    executablePath: binary,
    args: chromiumArgs(),
  };

  const ops = {};
  const startups = [];
  for (let i = 0; i < RUN_COUNTS.launch_first_page; i += 1) {
    const start = process.hrtime.bigint();
    const browser = await pkg.mod.launch(launchOpts);
    const page = await browser.newPage();
    await page.goto(url);
    startups.push(Number(process.hrtime.bigint() - start) / 1e6);
    await browser.close();
  }
  ops.launch_first_page = printRow("Launch + first page loaded", startups);

  const rssBefore = currentRssMib();
  const browser = await pkg.mod.launch(launchOpts);
  let rssAfter = rssBefore;
  let rssEnd = rssBefore;
  try {
    const page = await browser.newPage();
    await page.goto(url);
    rssAfter = currentRssMib();

    ops.evaluate = await bench("Evaluate `1 + 1`", RUN_COUNTS.evaluate, () =>
      page.evaluate(() => 1 + 1),
    );
    ops.locator_count = await bench("Locator count (`#btn`)", RUN_COUNTS.locator_count, async () =>
      (await page.$$("#btn")).length,
    );
    ops.read_text = await bench("Read element text (`#para`)", RUN_COUNTS.read_text, () =>
      page.$eval("#para", (el) => el.textContent),
    );
    ops.click = await bench("Click a button (`#btn`)", RUN_COUNTS.click, () =>
      page.click("#btn"),
    );
    ops.fill = await bench("Fill a field (`#field`, 11 chars)", RUN_COUNTS.fill, async () => {
      await page.$eval("#field", (el) => {
        el.value = "";
      });
      await page.type("#field", "hello world");
    });
    ops.screenshot = await bench("Viewport screenshot (PNG)", RUN_COUNTS.screenshot, () =>
      page.screenshot(),
    );
    ops.goto = await bench("`goto` a local page", RUN_COUNTS.goto, () => page.goto(url));
    rssEnd = currentRssMib();
  } finally {
    await browser.close();
  }

  console.log();
  console.log(
    `Node driving-process RSS (Puppeteer): ${rssBefore.toFixed(1)} MiB (before) -> ${rssAfter.toFixed(1)} MiB (1 browser) -> ${rssEnd.toFixed(1)} MiB (after ops)\n`,
  );

  return {
    id: "js_puppeteer",
    label: "JS Puppeteer",
    language: "javascript",
    framework: pkg.name,
    framework_version: pkg.version,
    runtime_version: process.version.replace(/^v/, ""),
    protocol: "cdp",
    status: "ok",
    notes: [],
    operations: ops,
    rss_mib: {
      before: Number(rssBefore.toFixed(1)),
      one_browser: Number(rssAfter.toFixed(1)),
      after_ops: Number(rssEnd.toFixed(1)),
    },
  };
}

async function buildSeleniumDriver(seleniumMod, chromeMod, binary, chromedriver) {
  const options = new chromeMod.Options();
  options.addArguments("--headless=new", ...chromiumArgs());
  if (binary) options.setChromeBinaryPath(binary);
  const service = new chromeMod.ServiceBuilder(chromedriver);
  return new seleniumMod.Builder()
    .forBrowser("chrome")
    .setChromeOptions(options)
    .setChromeService(service)
    .build();
}

async function benchSelenium(url, binary) {
  const pkg = tryRequire(["selenium-webdriver"]);
  const chromedriver = findChromedriverBinary();
  console.log("## JavaScript Selenium WebDriver (Node.js)\n");
  if (!pkg) {
    console.log("Skipped: `selenium-webdriver` is not installed.\n");
    return skippedEntry(
      "js_selenium",
      "JS Selenium",
      "selenium-webdriver",
      "webdriver",
      "selenium-webdriver not installed",
    );
  }
  if (!chromedriver) {
    console.log("Skipped: `chromedriver` / `chromium-driver` not found on `PATH`.\n");
    return skippedEntry(
      "js_selenium",
      "JS Selenium",
      pkg.name,
      "webdriver",
      "chromedriver not found on PATH",
    );
  }

  const chromeMod = require("selenium-webdriver/chrome");
  const { By } = pkg.mod;

  console.log("| Operation | Runs | Median | p95 | Fastest |");
  console.log("| --- | ---: | ---: | ---: | ---: |");

  const ops = {};
  const startups = [];
  for (let i = 0; i < RUN_COUNTS.launch_first_page; i += 1) {
    const start = process.hrtime.bigint();
    const driver = await buildSeleniumDriver(pkg.mod, chromeMod, binary, chromedriver);
    try {
      await driver.get(url);
      startups.push(Number(process.hrtime.bigint() - start) / 1e6);
    } finally {
      await driver.quit();
    }
  }
  ops.launch_first_page = printRow("Launch + first page loaded", startups);

  const rssBefore = currentRssMib();
  const driver = await buildSeleniumDriver(pkg.mod, chromeMod, binary, chromedriver);
  let rssAfter = rssBefore;
  let rssEnd = rssBefore;
  try {
    await driver.get(url);
    rssAfter = currentRssMib();

    ops.evaluate = await bench("Evaluate `1 + 1`", RUN_COUNTS.evaluate, () =>
      driver.executeScript("return 1 + 1"),
    );
    ops.locator_count = await bench("Locator count (`#btn`)", RUN_COUNTS.locator_count, async () =>
      (await driver.findElements(By.css("#btn"))).length,
    );
    ops.read_text = await bench("Read element text (`#para`)", RUN_COUNTS.read_text, async () => {
      const el = await driver.findElement(By.css("#para"));
      return el.getText();
    });
    ops.click = await bench("Click a button (`#btn`)", RUN_COUNTS.click, async () => {
      const el = await driver.findElement(By.css("#btn"));
      return el.click();
    });
    ops.fill = await bench("Fill a field (`#field`, 11 chars)", RUN_COUNTS.fill, async () => {
      const el = await driver.findElement(By.css("#field"));
      await el.clear();
      await el.sendKeys("hello world");
    });
    ops.screenshot = await bench("Viewport screenshot (PNG)", RUN_COUNTS.screenshot, () =>
      driver.takeScreenshot(),
    );
    ops.goto = await bench("`goto` a local page", RUN_COUNTS.goto, () => driver.get(url));
    rssEnd = currentRssMib();
  } finally {
    await driver.quit();
  }

  console.log();
  console.log(
    `Node driving-process RSS (selenium-webdriver): ${rssBefore.toFixed(1)} MiB (before) -> ${rssAfter.toFixed(1)} MiB (1 browser) -> ${rssEnd.toFixed(1)} MiB (after ops)\n`,
  );

  return {
    id: "js_selenium",
    label: "JS Selenium",
    language: "javascript",
    framework: pkg.name,
    framework_version: pkg.version,
    runtime_version: process.version.replace(/^v/, ""),
    protocol: "webdriver",
    status: "ok",
    notes: [],
    operations: ops,
    rss_mib: {
      before: Number(rssBefore.toFixed(1)),
      one_browser: Number(rssAfter.toFixed(1)),
      after_ops: Number(rssEnd.toFixed(1)),
    },
  };
}

async function main() {
  const args = parseArgs(process.argv.slice(2));
  const binary = findChromeBinary();

  console.log("# JavaScript Browser Automation Benchmark\n");
  console.log(
    `Node ${process.version}, ${os.cpus().length} cores, binary=${binary || "auto"}.\n`,
  );

  const runners = {
    playwright: ["js_playwright", "JS Playwright", "playwright", benchPlaywright],
    puppeteer: ["js_puppeteer", "JS Puppeteer", "cdp", benchPuppeteer],
    selenium: ["js_selenium", "JS Selenium", "webdriver", benchSelenium],
  };

  const { server, url } = await serveFixture();
  const engines = [];
  try {
    for (const key of args.engines) {
      const spec = runners[key];
      if (!spec) {
        console.error(`Unknown engine '${key}'`);
        process.exitCode = 2;
        return;
      }
      const [id, label, protocol, fn] = spec;
      try {
        engines.push(await fn(url, binary));
      } catch (err) {
        const message = err instanceof Error ? err.message : String(err);
        console.error(`${label} benchmark failed: ${message}\n`);
        engines.push({
          id,
          label,
          language: "javascript",
          framework: key,
          framework_version: "unknown",
          runtime_version: process.version.replace(/^v/, ""),
          protocol,
          status: "error",
          skip_reason: message,
          notes: [],
          operations: {},
          rss_mib: {},
        });
      }
    }
  } finally {
    server.close();
  }

  if (args.jsonOut) {
    fs.mkdirSync(path.dirname(args.jsonOut), { recursive: true });
    const payload = {
      schema_version: 1,
      environment: {
        os: process.platform,
        arch: process.arch,
        cpu_cores: os.cpus().length,
        node_version: process.version.replace(/^v/, ""),
        chrome_binary: binary || "auto",
      },
      engines,
    };
    fs.writeFileSync(args.jsonOut, `${JSON.stringify(payload, null, 2)}\n`, "utf8");
  }
}

await main();

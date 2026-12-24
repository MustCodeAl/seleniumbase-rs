import {
  Action,
  ActionPanel,
  Clipboard,
  Detail,
  Form,
  Icon,
  openExtensionPreferences,
  showToast,
  Toast,
  useNavigation,
} from "@raycast/api";
import { useState } from "react";
import { loadExtensionConfig } from "./lib/preferences";
import {
  BROWSER_OPTIONS,
  type BrowserId,
  buildDevtoolsCommand,
  type DevtoolsLaunchResult,
  formatCommandPreview,
  launchDevtoolsSession,
  PROXY_PRESETS,
  type ProxyPresetId,
  SbrsError,
  type VisibilityMode,
} from "./lib/sbrs";

interface DevtoolsFormValues {
  url: string;
  browser: BrowserId;
  proxyPreset: ProxyPresetId;
  customProxy: string;
  visibility: VisibilityMode;
  port: string;
}

function DevtoolsSessionDetail(props: { result: DevtoolsLaunchResult; commandPreview: string }) {
  const { result, commandPreview } = props;
  const endpointLines = [
    result.httpEndpoint ? `- **HTTP Endpoint:** \`${result.httpEndpoint}\`` : undefined,
    result.wsEndpoint ? `- **WebSocket URL:** \`${result.wsEndpoint}\`` : undefined,
    result.browserName ? `- **Browser:** ${result.browserName}` : undefined,
    result.pid > 0 ? `- **Process ID:** \`${result.pid}\`` : undefined,
  ].filter(Boolean);

  const markdown = [
    "# Browser Session Started",
    "",
    result.mode === "devtools"
      ? "Started detached `sbrs devtools` process."
      : "Started detached `sbrs open` process for Safari.",
    "",
    ...endpointLines,
    "",
    "## Command",
    "```bash",
    commandPreview,
    "```",
    result.rawOutput ? ["", "## Output", "```json", result.rawOutput, "```"].join("\n") : "",
  ]
    .filter((section) => section !== "")
    .join("\n");

  return (
    <Detail
      markdown={markdown}
      metadata={
        <Detail.Metadata>
          <Detail.Metadata.Label title="Mode" text={result.mode === "devtools" ? "DevTools CDP/BiDi" : "Safari Open"} />
          {result.browserName ? <Detail.Metadata.Label title="Browser" text={result.browserName} /> : null}
          {result.pid > 0 ? <Detail.Metadata.Label title="PID" text={String(result.pid)} /> : null}
          {result.httpEndpoint ? <Detail.Metadata.Label title="HTTP" text={result.httpEndpoint} /> : null}
          {result.wsEndpoint ? <Detail.Metadata.Label title="WebSocket" text={result.wsEndpoint} /> : null}
        </Detail.Metadata>
      }
      actions={
        <ActionPanel>
          {result.wsEndpoint ? (
            <Action.CopyToClipboard title="Copy WebSocket URL" content={result.wsEndpoint} />
          ) : null}
          {result.httpEndpoint ? (
            <Action.CopyToClipboard title="Copy HTTP Endpoint" content={result.httpEndpoint} />
          ) : null}
          <Action.CopyToClipboard title="Copy Command" content={commandPreview} />
          {result.pid > 0 ? (
            <Action
              title="Stop Browser Process"
              icon={Icon.Stop}
              style={Action.Style.Destructive}
              onAction={async () => {
                try {
                  process.kill(result.pid, "SIGTERM");
                  await showToast({
                    style: Toast.Style.Success,
                    title: "Sent SIGTERM to browser session",
                    message: `PID ${result.pid}`,
                  });
                } catch (error) {
                  await showToast({
                    style: Toast.Style.Failure,
                    title: "Could not stop process",
                    message: error instanceof Error ? error.message : String(error),
                  });
                }
              }}
            />
          ) : null}
        </ActionPanel>
      }
    />
  );
}

export default function OpenDevtoolsCommand() {
  const config = loadExtensionConfig();
  const { push } = useNavigation();

  const [browser, setBrowser] = useState<BrowserId>("chrome");
  const [proxyPreset, setProxyPreset] = useState<ProxyPresetId>(config.defaultProxyPreset);
  const [customProxy, setCustomProxy] = useState("");
  const [url, setUrl] = useState("");
  const [visibility, setVisibility] = useState<VisibilityMode>("visible");
  const [port, setPort] = useState("9222");
  const [isLaunching, setIsLaunching] = useState(false);
  const [validationError, setValidationError] = useState<string | undefined>(undefined);

  const selectedBrowser = BROWSER_OPTIONS.find((item) => item.id === browser);
  const isSafari = browser === "safari";

  const handleSubmit = async (values: DevtoolsFormValues) => {
    setValidationError(undefined);
    setIsLaunching(true);
    const toast = await showToast({
      style: Toast.Style.Animated,
      title: `Launching ${selectedBrowser?.title ?? values.browser}`,
    });

    try {
      const built = buildDevtoolsCommand({
        browser: values.browser,
        url: values.url,
        proxyPreset: values.proxyPreset,
        customProxy: values.customProxy,
        visibility: values.visibility,
        port: values.port,
      });
      const preview = formatCommandPreview(config.sbrsBin, built.args);
      const result = await launchDevtoolsSession(
        config.sbrsBin,
        {
          browser: values.browser,
          url: values.url,
          proxyPreset: values.proxyPreset,
          customProxy: values.customProxy,
          visibility: values.visibility,
          port: values.port,
        },
        config.workspaceDir,
      );

      toast.style = Toast.Style.Success;
      toast.title = result.httpEndpoint ? "DevTools ready" : "Browser launched";
      toast.message = result.httpEndpoint ?? (result.pid > 0 ? `PID ${result.pid}` : preview);
      push(<DevtoolsSessionDetail result={result} commandPreview={preview} />);
    } catch (error) {
      const message =
        error instanceof SbrsError
          ? `${error.message} ${error.remediation}`
          : error instanceof Error
            ? error.message
            : String(error);
      setValidationError(message);
      toast.style = Toast.Style.Failure;
      toast.title = error instanceof SbrsError ? error.title : "Launch failed";
      toast.message = message;
    } finally {
      setIsLaunching(false);
    }
  };

  const handleCopyCommand = async () => {
    try {
      const built = buildDevtoolsCommand({
        browser,
        url,
        proxyPreset,
        customProxy,
        visibility,
        port,
      });
      const preview = formatCommandPreview(config.sbrsBin, built.args);
      await Clipboard.copy(preview);
      await showToast({
        style: Toast.Style.Success,
        title: "Copied CLI command",
        message: preview,
      });
    } catch (error) {
      await showToast({
        style: Toast.Style.Failure,
        title: "Cannot build command",
        message: error instanceof Error ? error.message : String(error),
      });
    }
  };

  return (
    <Form
      isLoading={isLaunching}
      navigationTitle="Open Browser DevTools"
      actions={
        <ActionPanel>
          <Action.SubmitForm title="Launch Browser" icon={Icon.Globe} onSubmit={handleSubmit} />
          <Action title="Copy CLI Command" icon={Icon.Clipboard} onAction={handleCopyCommand} />
          <Action
            title="Open Extension Preferences"
            icon={Icon.Gear}
            onAction={openExtensionPreferences}
          />
        </ActionPanel>
      }
    >
      {validationError ? <Form.Description title="Error" text={validationError} /> : null}

      <Form.TextField
        id="url"
        title="Start URL"
        placeholder="https://example.com (optional)"
        value={url}
        onChange={setUrl}
        info="Optional starting page. Passed as --start-page for sbrs devtools or positional URL for Safari."
      />

      <Form.Dropdown
        id="browser"
        title="Browser"
        value={browser}
        onChange={(value) => setBrowser(value as BrowserId)}
        info={selectedBrowser?.note}
      >
        {BROWSER_OPTIONS.map((item) => (
          <Form.Dropdown.Item key={item.id} value={item.id} title={item.title} />
        ))}
      </Form.Dropdown>

      <Form.Dropdown
        id="proxyPreset"
        title="Proxy Preset"
        value={proxyPreset}
        onChange={(value) => setProxyPreset(value as ProxyPresetId)}
      >
        {PROXY_PRESETS.map((preset) => (
          <Form.Dropdown.Item key={preset.id} value={preset.id} title={preset.title} />
        ))}
      </Form.Dropdown>

      {proxyPreset === "custom" ? (
        <Form.TextField
          id="customProxy"
          title="Custom Proxy"
          placeholder="http://127.0.0.1:8080 or socks5://127.0.0.1:9050"
          value={customProxy}
          onChange={setCustomProxy}
        />
      ) : null}

      <Form.Dropdown
        id="visibility"
        title="Window Mode"
        value={visibility}
        onChange={(value) => setVisibility(value as VisibilityMode)}
      >
        <Form.Dropdown.Item value="visible" title="Visible (--headed)" />
        <Form.Dropdown.Item value="headless" title="Headless (--headless)" />
      </Form.Dropdown>

      {!isSafari ? (
        <Form.TextField
          id="port"
          title="DevTools Port"
          placeholder="9222"
          value={port}
          onChange={setPort}
          info="Bound on 127.0.0.1. Set 0 to let the browser choose a free port."
        />
      ) : (
        <Form.Description
          title="Safari Notice"
          text="sbrs devtools targets Chromium and Firefox. Safari launches through sbrs --browser safari open."
        />
      )}
    </Form>
  );
}

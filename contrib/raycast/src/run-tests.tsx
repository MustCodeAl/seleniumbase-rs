import {
  Action,
  ActionPanel,
  Color,
  Detail,
  Icon,
  List,
  openExtensionPreferences,
  showToast,
  Toast,
  useNavigation,
} from "@raycast/api";
import { useCallback, useEffect, useState } from "react";
import { loadExtensionConfig } from "./lib/preferences";
import {
  type CommandResult,
  discoverLocalTargets,
  formatCommandPreview,
  type LocalTestTarget,
  PROXY_PRESETS,
  type ProxyPresetId,
  resolveProxyAddress,
  runBinary,
  SbrsError,
  TEST_RUN_TIMEOUT_MS,
  validateTestFilter,
} from "./lib/sbrs";

interface RunOutputState {
  targetLabel: string;
  commandPreview: string;
  result?: CommandResult;
  error?: SbrsError;
  isRunning: boolean;
}

function TestExecutionDetail(props: {
  initialState: RunOutputState;
  onRerun: () => Promise<CommandResult>;
}) {
  const [state, setState] = useState<RunOutputState>(props.initialState);

  const runNow = useCallback(async () => {
    setState((prev) => ({ ...prev, isRunning: true, error: undefined }));
    const toast = await showToast({
      style: Toast.Style.Animated,
      title: `Running ${props.initialState.targetLabel}`,
    });
    try {
      const result = await props.onRerun();
      setState((prev) => ({ ...prev, isRunning: false, result, error: undefined }));
      const ok = result.exitCode === 0;
      toast.style = ok ? Toast.Style.Success : Toast.Style.Failure;
      toast.title = ok ? "Run passed" : `Run failed (exit ${result.exitCode})`;
      toast.message = `${(result.durationMs / 1000).toFixed(1)}s`;
    } catch (error) {
      const sbrsErr =
        error instanceof SbrsError
          ? error
          : new SbrsError({
              kind: "exit_error",
              title: "Execution failed",
              message: error instanceof Error ? error.message : String(error),
              remediation: "Check workspace directory and sbrs binary path in extension preferences.",
            });
      setState((prev) => ({ ...prev, isRunning: false, error: sbrsErr }));
      toast.style = Toast.Style.Failure;
      toast.title = sbrsErr.title;
      toast.message = sbrsErr.message;
    }
  }, [props]);

  useEffect(() => {
    runNow().catch((err: unknown) => {
      showToast({
        style: Toast.Style.Failure,
        title: "Failed to run target",
        message: err instanceof Error ? err.message : String(err),
      }).catch((toastErr: unknown) => console.error(toastErr));
    });
  }, [runNow]);

  const combinedOutput = state.result
    ? [state.result.stdout.trim(), state.result.stderr.trim()].filter(Boolean).join("\n\n")
    : state.error
      ? [state.error.message, state.error.stdout.trim(), state.error.stderr.trim()]
          .filter(Boolean)
          .join("\n\n")
      : "";

  const statusText = state.isRunning
    ? "Running..."
    : state.error
      ? `Error: ${state.error.title}`
      : state.result?.exitCode === 0
        ? "Passed (exit 0)"
        : `Failed (exit ${state.result?.exitCode ?? 1})`;

  const statusColor = state.isRunning
    ? Color.Blue
    : state.result?.exitCode === 0 && !state.error
      ? Color.Green
      : Color.Red;

  const markdown = [
    `# ${state.targetLabel}`,
    "",
    "## Command",
    "```bash",
    state.commandPreview,
    "```",
    "",
    "## Output",
    state.isRunning
      ? "_Command is running. Output appears once the process finishes._"
      : combinedOutput
        ? ["```text", combinedOutput, "```"].join("\n")
        : "_Process produced no stdout or stderr output._",
    state.error ? `\n### Remediation\n${state.error.remediation}` : "",
  ]
    .filter((section) => section !== "")
    .join("\n");

  return (
    <Detail
      isLoading={state.isRunning}
      navigationTitle={state.targetLabel}
      markdown={markdown}
      metadata={
        <Detail.Metadata>
          <Detail.Metadata.TagList title="Status">
            <Detail.Metadata.TagList.Item text={statusText} color={statusColor} />
          </Detail.Metadata.TagList>
          {state.result ? (
            <Detail.Metadata.Label
              title="Duration"
              text={`${(state.result.durationMs / 1000).toFixed(2)}s`}
            />
          ) : null}
          {state.result ? (
            <Detail.Metadata.Label title="Exit Code" text={String(state.result.exitCode)} />
          ) : null}
        </Detail.Metadata>
      }
      actions={
        <ActionPanel>
          <Action title="Run Again" icon={Icon.ArrowClockwise} onAction={runNow} />
          <Action.CopyToClipboard title="Copy Output" content={combinedOutput || statusText} />
          <Action.CopyToClipboard title="Copy Command" content={state.commandPreview} />
        </ActionPanel>
      }
    />
  );
}

export default function RunTestsCommand() {
  const config = loadExtensionConfig();
  const { push } = useNavigation();

  const [targets, setTargets] = useState<LocalTestTarget[]>([]);
  const [isLoading, setIsLoading] = useState(true);
  const [errorState, setErrorState] = useState<{ title: string; detail: string } | undefined>(undefined);
  const [listWarning, setListWarning] = useState<string | undefined>(undefined);
  const [searchText, setSearchText] = useState("");
  const [proxyPreset, setProxyPreset] = useState<ProxyPresetId>(config.defaultProxyPreset);

  const loadTargets = useCallback(async () => {
    setIsLoading(true);
    setErrorState(undefined);
    setListWarning(undefined);

    try {
      const discovered = await discoverLocalTargets(config.sbrsBin, config.workspaceDir);
      setTargets(discovered.targets);
      setListWarning(discovered.testListWarning);
    } catch (error) {
      const title = error instanceof SbrsError ? error.title : "Failed to discover tests";
      const detail =
        error instanceof SbrsError
          ? `${error.message} ${error.remediation}`
          : error instanceof Error
            ? error.message
            : String(error);
      setErrorState({ title, detail });
      await showToast({ style: Toast.Style.Failure, title, message: detail });
    } finally {
      setIsLoading(false);
    }
  }, [config.sbrsBin, config.workspaceDir]);

  useEffect(() => {
    loadTargets().catch((err: unknown) => {
      showToast({
        style: Toast.Style.Failure,
        title: "Failed to load targets",
        message: err instanceof Error ? err.message : String(err),
      }).catch((toastErr: unknown) => console.error(toastErr));
    });
  }, [loadTargets]);

  const buildRunArgs = (target: LocalTestTarget, headless: boolean): string[] => {
    const args: string[] = [];
    const proxy = resolveProxyAddress(proxyPreset);
    if (proxy) {
      args.push("--proxy", proxy);
    }
    args.push(headless ? "--headless" : "--headed");
    if (target.kind === "scenario" && target.filePath) {
      args.push("run-scenario", "--file", target.filePath);
    } else {
      args.push("test", target.name, "--no-capture");
    }
    return args;
  };

  const launchTarget = (target: LocalTestTarget, headless: boolean) => {
    const args = buildRunArgs(target, headless);
    const preview = formatCommandPreview(config.sbrsBin, args);
    push(
      <TestExecutionDetail
        initialState={{
          targetLabel: target.name,
          commandPreview: preview,
          isRunning: true,
        }}
        onRerun={() =>
          runBinary(config.sbrsBin, args, {
            cwd: config.workspaceDir,
            timeoutMs: TEST_RUN_TIMEOUT_MS,
            allowNonZeroExit: true,
          })
        }
      />,
    );
  };

  const launchCustomFilter = async (rawFilter: string, headless: boolean) => {
    try {
      const filter = validateTestFilter(rawFilter);
      launchTarget(
        {
          id: `custom:${filter}`,
          name: filter,
          kind: "rust_test",
          subtitle: "Custom sbrs test filter",
        },
        headless,
      );
    } catch (error) {
      await showToast({
        style: Toast.Style.Failure,
        title: "Invalid test filter",
        message: error instanceof Error ? error.message : String(error),
      });
    }
  };

  const filteredTargets = targets.filter((target) => {
    const q = searchText.trim().toLowerCase();
    if (!q) {
      return true;
    }
    return target.name.toLowerCase().includes(q) || target.subtitle.toLowerCase().includes(q);
  });

  const scenarios = filteredTargets.filter((item) => item.kind === "scenario");
  const rustTests = filteredTargets.filter((item) => item.kind === "rust_test");
  const trimmedSearch = searchText.trim();

  return (
    <List
      isLoading={isLoading}
      searchText={searchText}
      onSearchTextChange={setSearchText}
      searchBarPlaceholder={`Filter tests or scenarios in ${config.workspaceDir}`}
      searchBarAccessory={
        <List.Dropdown
          tooltip="Proxy Preset"
          value={proxyPreset}
          onChange={(value) => setProxyPreset(value as ProxyPresetId)}
        >
          {PROXY_PRESETS.filter((preset) => preset.id !== "custom").map((preset) => (
            <List.Dropdown.Item key={preset.id} value={preset.id} title={preset.title} />
          ))}
        </List.Dropdown>
      }
    >
      {errorState ? (
        <List.EmptyView
          icon={{ source: Icon.ExclamationMark, tintColor: Color.Red }}
          title={errorState.title}
          description={errorState.detail}
          actions={
            <ActionPanel>
              <Action title="Retry Discovery" icon={Icon.ArrowClockwise} onAction={loadTargets} />
              <Action
                title="Open Extension Preferences"
                icon={Icon.Gear}
                onAction={openExtensionPreferences}
              />
            </ActionPanel>
          }
        />
      ) : null}

      {!errorState && !isLoading && filteredTargets.length === 0 && !trimmedSearch ? (
        <List.EmptyView
          icon={Icon.Terminal}
          title="No tests or scenarios found"
          description={
            listWarning
              ? `${listWarning} Set Default Workspace Directory to a Rust project or folder with scenario JSON files.`
              : `No Cargo tests or JSON scenarios were discovered in ${config.workspaceDir}.`
          }
          actions={
            <ActionPanel>
              <Action title="Refresh List" icon={Icon.ArrowClockwise} onAction={loadTargets} />
              <Action
                title="Open Extension Preferences"
                icon={Icon.Gear}
                onAction={openExtensionPreferences}
              />
              <Action.ShowInFinder title="Open Workspace in Finder" path={config.workspaceDir} />
            </ActionPanel>
          }
        />
      ) : null}

      {listWarning && !errorState && filteredTargets.length > 0 ? (
        <List.Section title="Discovery Notice">
          <List.Item
            icon={{ source: Icon.Warning, tintColor: Color.Yellow }}
            title="Cargo test discovery skipped"
            subtitle={listWarning}
            actions={
              <ActionPanel>
                <Action title="Retry Discovery" icon={Icon.ArrowClockwise} onAction={loadTargets} />
                <Action
                  title="Open Extension Preferences"
                  icon={Icon.Gear}
                  onAction={openExtensionPreferences}
                />
              </ActionPanel>
            }
          />
        </List.Section>
      ) : null}

      {!errorState && trimmedSearch ? (
        <List.Section title="Run Filter Directly">
          <List.Item
            icon={Icon.Play}
            title={`Run sbrs test "${trimmedSearch}"`}
            subtitle="Execute matching Rust tests in workspace"
            actions={
              <ActionPanel>
                <Action
                  title="Run Headless"
                  icon={Icon.Play}
                  onAction={() => {
                    launchCustomFilter(trimmedSearch, true).catch((err: unknown) => {
                      showToast({
                        style: Toast.Style.Failure,
                        title: "Failed to launch test filter",
                        message: err instanceof Error ? err.message : String(err),
                      }).catch((toastErr: unknown) => console.error(toastErr));
                    });
                  }}
                />
                <Action
                  title="Run Visible Browser"
                  icon={Icon.Eye}
                  onAction={() => {
                    launchCustomFilter(trimmedSearch, false).catch((err: unknown) => {
                      showToast({
                        style: Toast.Style.Failure,
                        title: "Failed to launch test filter",
                        message: err instanceof Error ? err.message : String(err),
                      }).catch((toastErr: unknown) => console.error(toastErr));
                    });
                  }}
                />
              </ActionPanel>
            }
          />
        </List.Section>
      ) : null}

      {scenarios.length > 0 ? (
        <List.Section title={`JSON Scenarios (${scenarios.length})`}>
          {scenarios.map((target) => {
            const headlessCmd = formatCommandPreview(config.sbrsBin, buildRunArgs(target, true));
            return (
              <List.Item
                key={target.id}
                icon={{ source: Icon.Document, tintColor: Color.Blue }}
                title={target.name}
                subtitle={target.subtitle}
                accessories={[{ tag: "Scenario" }]}
                actions={
                  <ActionPanel>
                    <Action
                      title="Run Scenario (Headless)"
                      icon={Icon.Play}
                      onAction={() => launchTarget(target, true)}
                    />
                    <Action
                      title="Run Scenario (Visible)"
                      icon={Icon.Eye}
                      onAction={() => launchTarget(target, false)}
                    />
                    <Action.CopyToClipboard title="Copy Command" content={headlessCmd} />
                    {target.filePath ? (
                      <Action.ShowInFinder title="Reveal Scenario in Finder" path={target.filePath} />
                    ) : null}
                    <Action title="Refresh Targets" icon={Icon.ArrowClockwise} onAction={loadTargets} />
                  </ActionPanel>
                }
              />
            );
          })}
        </List.Section>
      ) : null}

      {rustTests.length > 0 ? (
        <List.Section title={`Rust Tests (${rustTests.length})`}>
          {rustTests.map((target) => {
            const headlessCmd = formatCommandPreview(config.sbrsBin, buildRunArgs(target, true));
            return (
              <List.Item
                key={target.id}
                icon={{ source: Icon.CheckCircle, tintColor: Color.Green }}
                title={target.name}
                subtitle={target.subtitle}
                accessories={[{ tag: "Cargo Test" }]}
                actions={
                  <ActionPanel>
                    <Action
                      title="Run Test (Headless)"
                      icon={Icon.Play}
                      onAction={() => launchTarget(target, true)}
                    />
                    <Action
                      title="Run Test (Visible)"
                      icon={Icon.Eye}
                      onAction={() => launchTarget(target, false)}
                    />
                    <Action.CopyToClipboard title="Copy Command" content={headlessCmd} />
                    <Action title="Refresh Targets" icon={Icon.ArrowClockwise} onAction={loadTargets} />
                  </ActionPanel>
                }
              />
            );
          })}
        </List.Section>
      ) : null}
    </List>
  );
}

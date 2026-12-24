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
  formatCommandPreview,
  loadAllPlugins,
  type PluginSummary,
  runBinary,
  SbrsError,
  validatePluginName,
} from "./lib/sbrs";

type PluginFilter = "all" | "built-in" | "installed" | "catalog";

function PluginInfoDetail(props: {
  plugin: PluginSummary;
  sbrsBin: string;
  workspaceDir: string;
}) {
  const { plugin, sbrsBin, workspaceDir } = props;
  const [infoText, setInfoText] = useState<string>("");
  const [isLoading, setIsLoading] = useState(plugin.source === "built-in");
  const [errorMessage, setErrorMessage] = useState<string | undefined>(undefined);

  useEffect(() => {
    let cancelled = false;
    if (plugin.source !== "built-in") {
      setIsLoading(false);
      return;
    }
    const fetchInfo = async () => {
      try {
        const name = validatePluginName(plugin.name);
        const res = await runBinary(sbrsBin, ["plugin", "info", name], { cwd: workspaceDir });
        if (!cancelled) {
          setInfoText(res.stdout.trim());
        }
      } catch (error) {
        if (!cancelled) {
          setErrorMessage(error instanceof Error ? error.message : String(error));
        }
      } finally {
        if (!cancelled) {
          setIsLoading(false);
        }
      }
    };
    fetchInfo().catch((err: unknown) => {
      showToast({
        style: Toast.Style.Failure,
        title: "Failed to load plugin info",
        message: err instanceof Error ? err.message : String(err),
      }).catch((toastErr: unknown) => console.error(toastErr));
    });
    return () => {
      cancelled = true;
    };
  }, [plugin.name, plugin.source, sbrsBin, workspaceDir]);

  const capabilityRows =
    plugin.capabilities.length > 0
      ? [
          "## Declared Capabilities",
          "",
          "| Capability | Risk | Enforcement | Operator Grant |",
          "| --- | --- | --- | --- |",
          ...plugin.capabilities.map(
            (cap) =>
              `| \`${cap.name}\` | ${cap.risk} | ${cap.enforced ? "enforced" : "declared only"} | ${
                cap.requiresOperator ? "required" : "no"
              } |`,
          ),
        ].join("\n")
      : "";

  const markdown = [
    `# ${plugin.name}`,
    "",
    plugin.summary || "No summary provided.",
    "",
    capabilityRows,
    infoText ? ["", "## CLI Metadata (`sbrs plugin info`)", "```text", infoText, "```"].join("\n") : "",
    errorMessage ? `\n## Error\n${errorMessage}` : "",
  ]
    .filter((section) => section !== "")
    .join("\n");

  const runFlag = formatCommandPreview(sbrsBin, ["--plugin", plugin.name]);

  return (
    <Detail
      isLoading={isLoading}
      navigationTitle={`Plugin: ${plugin.name}`}
      markdown={markdown}
      metadata={
        <Detail.Metadata>
          <Detail.Metadata.Label title="Source" text={plugin.sourceLabel} />
          <Detail.Metadata.Label title="Category" text={plugin.category} />
          <Detail.Metadata.TagList title="Status">
            <Detail.Metadata.TagList.Item
              text={plugin.enabled ? "Enabled" : plugin.installed ? "Disabled" : "Not Installed"}
              color={plugin.enabled ? Color.Green : plugin.installed ? Color.SecondaryText : Color.Blue}
            />
          </Detail.Metadata.TagList>
          {plugin.highestRisk ? (
            <Detail.Metadata.Label title="Highest Risk" text={plugin.highestRisk} />
          ) : null}
        </Detail.Metadata>
      }
      actions={
        <ActionPanel>
          <Action.CopyToClipboard title="Copy --plugin Flag" content={`--plugin ${plugin.name}`} />
          <Action.CopyToClipboard title="Copy Full Command Prefix" content={runFlag} />
          {infoText ? <Action.CopyToClipboard title="Copy Plugin Info" content={infoText} /> : null}
        </ActionPanel>
      }
    />
  );
}

export default function ManagePluginsCommand() {
  const config = loadExtensionConfig();
  const { push } = useNavigation();

  const [plugins, setPlugins] = useState<PluginSummary[]>([]);
  const [filter, setFilter] = useState<PluginFilter>("all");
  const [isLoading, setIsLoading] = useState(true);
  const [errorState, setErrorState] = useState<{ title: string; detail: string } | undefined>(undefined);

  const refreshPlugins = useCallback(async () => {
    setIsLoading(true);
    setErrorState(undefined);
    try {
      const items = await loadAllPlugins(config.sbrsBin, config.workspaceDir);
      setPlugins(items);
    } catch (error) {
      const title = error instanceof SbrsError ? error.title : "Failed to load plugins";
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
    refreshPlugins().catch((err: unknown) => {
      showToast({
        style: Toast.Style.Failure,
        title: "Failed to refresh plugins",
        message: err instanceof Error ? err.message : String(err),
      }).catch((toastErr: unknown) => console.error(toastErr));
    });
  }, [refreshPlugins]);

  const mutatePlugin = async (action: "enable" | "disable" | "install" | "uninstall", rawName: string) => {
    let name: string;
    try {
      name = validatePluginName(rawName);
    } catch (error) {
      await showToast({
        style: Toast.Style.Failure,
        title: "Invalid plugin name",
        message: error instanceof Error ? error.message : String(error),
      });
      return;
    }

    const toast = await showToast({
      style: Toast.Style.Animated,
      title: `Running sbrs plugin ${action} ${name}`,
    });

    try {
      const res = await runBinary(config.sbrsBin, ["plugin", action, name], {
        cwd: config.workspaceDir,
        timeoutMs: action === "install" ? 120_000 : 15_000,
      });
      toast.style = Toast.Style.Success;
      toast.title = `Plugin ${action} succeeded`;
      toast.message = res.stdout.trim() || name;
      await refreshPlugins();
    } catch (error) {
      toast.style = Toast.Style.Failure;
      toast.title = error instanceof SbrsError ? error.title : `Plugin ${action} failed`;
      toast.message = error instanceof Error ? error.message : String(error);
    }
  };

  const visible = plugins.filter((item) => (filter === "all" ? true : item.source === filter));
  const installedPlugins = visible.filter((item) => item.source === "installed");
  const builtinPlugins = visible.filter((item) => item.source === "built-in");
  const catalogPlugins = visible.filter((item) => item.source === "catalog");

  const renderPluginItem = (plugin: PluginSummary) => {
    const statusTag = plugin.enabled
      ? { value: "Enabled", color: Color.Green }
      : plugin.source === "catalog"
        ? { value: "Catalog", color: Color.Blue }
        : { value: "Disabled", color: Color.SecondaryText };

    const riskTag = plugin.highestRisk
      ? {
          value: `Risk: ${plugin.highestRisk}`,
          color:
            plugin.highestRisk === "high"
              ? Color.Red
              : plugin.highestRisk === "medium"
                ? Color.Orange
                : Color.SecondaryText,
        }
      : undefined;

    const accessories: List.Item.Accessory[] = [
      { tag: plugin.category },
      ...(riskTag ? [{ tag: riskTag }] : []),
      { tag: statusTag },
    ];

    return (
      <List.Item
        key={`${plugin.source}:${plugin.name}`}
        icon={
          plugin.source === "built-in"
            ? Icon.Box
            : plugin.source === "installed"
              ? Icon.Plug
              : Icon.Download
        }
        title={plugin.name}
        subtitle={plugin.summary}
        accessories={accessories}
        actions={
          <ActionPanel>
            <Action
              title="Inspect Capabilities & Details"
              icon={Icon.Info}
              onAction={() =>
                push(
                  <PluginInfoDetail
                    plugin={plugin}
                    sbrsBin={config.sbrsBin}
                    workspaceDir={config.workspaceDir}
                  />,
                )
              }
            />
            {plugin.source === "installed" ? (
              plugin.enabled ? (
                <Action
                  title="Disable Plugin"
                  icon={Icon.XMarkCircle}
                  onAction={() => {
                    mutatePlugin("disable", plugin.name).catch((err: unknown) => {
                      showToast({
                        style: Toast.Style.Failure,
                        title: "Failed to disable plugin",
                        message: err instanceof Error ? err.message : String(err),
                      }).catch((toastErr: unknown) => console.error(toastErr));
                    });
                  }}
                />
              ) : (
                <Action
                  title="Enable Plugin"
                  icon={Icon.CheckCircle}
                  onAction={() => {
                    mutatePlugin("enable", plugin.name).catch((err: unknown) => {
                      showToast({
                        style: Toast.Style.Failure,
                        title: "Failed to enable plugin",
                        message: err instanceof Error ? err.message : String(err),
                      }).catch((toastErr: unknown) => console.error(toastErr));
                    });
                  }}
                />
              )
            ) : null}
            {plugin.source === "catalog" ? (
              <Action
                title="Install from Catalog"
                icon={Icon.Download}
                onAction={() => {
                  mutatePlugin("install", plugin.name).catch((err: unknown) => {
                    showToast({
                      style: Toast.Style.Failure,
                      title: "Failed to install plugin",
                      message: err instanceof Error ? err.message : String(err),
                    }).catch((toastErr: unknown) => console.error(toastErr));
                  });
                }}
              />
            ) : null}
            {plugin.source === "installed" ? (
              <Action
                title="Uninstall Plugin"
                icon={Icon.Trash}
                style={Action.Style.Destructive}
                onAction={() => {
                  mutatePlugin("uninstall", plugin.name).catch((err: unknown) => {
                    showToast({
                      style: Toast.Style.Failure,
                      title: "Failed to uninstall plugin",
                      message: err instanceof Error ? err.message : String(err),
                    }).catch((toastErr: unknown) => console.error(toastErr));
                  });
                }}
              />
            ) : null}
            <Action.CopyToClipboard title="Copy --plugin Flag" content={`--plugin ${plugin.name}`} />
            <Action title="Refresh Plugins" icon={Icon.ArrowClockwise} onAction={refreshPlugins} />
          </ActionPanel>
        }
      />
    );
  };

  return (
    <List
      isLoading={isLoading}
      searchBarPlaceholder="Search built-in, installed, and catalog plugins"
      searchBarAccessory={
        <List.Dropdown
          tooltip="Filter Plugins"
          value={filter}
          onChange={(value) => setFilter(value as PluginFilter)}
        >
          <List.Dropdown.Item value="all" title="All Plugins" />
          <List.Dropdown.Item value="installed" title="Installed User Plugins" />
          <List.Dropdown.Item value="built-in" title="Built-in Plugins" />
          <List.Dropdown.Item value="catalog" title="Community Catalog" />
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
              <Action title="Retry" icon={Icon.ArrowClockwise} onAction={refreshPlugins} />
              <Action
                title="Open Extension Preferences"
                icon={Icon.Gear}
                onAction={openExtensionPreferences}
              />
            </ActionPanel>
          }
        />
      ) : null}

      {!errorState && !isLoading && visible.length === 0 ? (
        <List.EmptyView
          icon={Icon.Plug}
          title="No plugins match this filter"
          description="Install a community plugin or switch the filter to view built-in plugins."
          actions={
            <ActionPanel>
              <Action title="Refresh Plugins" icon={Icon.ArrowClockwise} onAction={refreshPlugins} />
              <Action
                title="Open Extension Preferences"
                icon={Icon.Gear}
                onAction={openExtensionPreferences}
              />
            </ActionPanel>
          }
        />
      ) : null}

      {installedPlugins.length > 0 ? (
        <List.Section title={`Installed User Plugins (${installedPlugins.length})`}>
          {installedPlugins.map(renderPluginItem)}
        </List.Section>
      ) : null}

      {builtinPlugins.length > 0 ? (
        <List.Section title={`Built-in Plugins (${builtinPlugins.length})`}>
          {builtinPlugins.map(renderPluginItem)}
        </List.Section>
      ) : null}

      {catalogPlugins.length > 0 ? (
        <List.Section title={`Community Catalog (${catalogPlugins.length})`}>
          {catalogPlugins.map(renderPluginItem)}
        </List.Section>
      ) : null}
    </List>
  );
}

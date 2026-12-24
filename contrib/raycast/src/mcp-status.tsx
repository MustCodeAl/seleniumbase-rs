import {
  Action,
  ActionPanel,
  Clipboard,
  Color,
  Detail,
  Icon,
  List,
  openExtensionPreferences,
  showToast,
  Toast,
  useNavigation,
} from "@raycast/api";
import * as os from "node:os";
import * as path from "node:path";
import { useCallback, useEffect, useState } from "react";
import { loadExtensionConfig } from "./lib/preferences";
import {
  buildMcpClientConfigJson,
  DEFAULT_MCP_HTTP_LISTEN,
  MCP_SERVER_PROFILES,
  type McpClientStatus,
  type McpConfigTemplateClientId,
  type McpHttpProbe,
  type McpServerProfile,
  parseMcpClientsOutput,
  probeLocalMcpHttp,
  runBinary,
  SbrsError,
  startLocalMcpHttpServer,
} from "./lib/sbrs";

const QUICK_CONFIG_CLIENTS: readonly {
  id: McpConfigTemplateClientId;
  title: string;
  installId: string;
  note: string;
}[] = [
  {
    id: "raycast",
    title: "Raycast",
    installId: "raycast",
    note: "Import via Manage MCP Servers or write ~/.config/raycast/mcp-config.json",
  },
  {
    id: "cursor",
    title: "Cursor",
    installId: "cursor",
    note: "Uses ~/.cursor/mcp.json with type: stdio",
  },
  {
    id: "claude-desktop",
    title: "Claude Desktop",
    installId: "claude-desktop",
    note: "Uses claude_desktop_config.json",
  },
  {
    id: "claude",
    title: "Claude Code",
    installId: "claude",
    note: "Registered via claude mcp add-json",
  },
  {
    id: "antigravity",
    title: "Antigravity",
    installId: "antigravity",
    note: "Uses ~/.gemini/config/mcp_config.json",
  },
];

function ConfigSnippetDetail(props: {
  title: string;
  jsonSnippet: string;
  installCmd: string;
  note: string;
}) {
  const markdown = [
    `# ${props.title} MCP Configuration`,
    "",
    props.note,
    "",
    "```json",
    props.jsonSnippet.trimEnd(),
    "```",
    "",
    "## CLI Registration",
    "```bash",
    props.installCmd,
    "```",
  ].join("\n");

  return (
    <Detail
      navigationTitle={`${props.title} MCP Config`}
      markdown={markdown}
      actions={
        <ActionPanel>
          <Action.CopyToClipboard title="Copy Config JSON" content={props.jsonSnippet} />
          <Action.CopyToClipboard title="Copy Install Command" content={props.installCmd} />
        </ActionPanel>
      }
    />
  );
}

export default function McpStatusCommand() {
  const config = loadExtensionConfig();
  const { push } = useNavigation();

  const [profile, setProfile] = useState<McpServerProfile>("cdp");
  const [versionText, setVersionText] = useState<string>("");
  const [httpProbe, setHttpProbe] = useState<McpHttpProbe | undefined>(undefined);
  const [clients, setClients] = useState<McpClientStatus[]>([]);
  const [isLoading, setIsLoading] = useState(true);
  const [errorState, setErrorState] = useState<{ title: string; detail: string } | undefined>(undefined);

  const defaultOutputDir = path.join(os.homedir(), ".local", "share", "sbrs-mcp");

  const refreshStatus = useCallback(async () => {
    setIsLoading(true);
    setErrorState(undefined);
    try {
      const [clientsRes, versionRes, probe] = await Promise.all([
        runBinary(config.sbrsMcpBin, ["clients"], { cwd: config.workspaceDir }),
        runBinary(config.sbrsMcpBin, ["--version"], { cwd: config.workspaceDir }),
        probeLocalMcpHttp(DEFAULT_MCP_HTTP_LISTEN),
      ]);
      setClients(parseMcpClientsOutput(clientsRes.stdout));
      setVersionText(versionRes.stdout.trim());
      setHttpProbe(probe);
    } catch (error) {
      const title = error instanceof SbrsError ? error.title : "Failed to inspect sbrs-mcp";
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
  }, [config.sbrsMcpBin, config.workspaceDir]);

  useEffect(() => {
    refreshStatus().catch((err: unknown) => {
      showToast({
        style: Toast.Style.Failure,
        title: "Failed to refresh MCP status",
        message: err instanceof Error ? err.message : String(err),
      }).catch((toastErr: unknown) => console.error(toastErr));
    });
  }, [refreshStatus]);

  const handleStartHttpServer = async () => {
    const toast = await showToast({
      style: Toast.Style.Animated,
      title: `Starting sbrs-mcp (${profile}) on ${DEFAULT_MCP_HTTP_LISTEN}`,
    });
    try {
      const started = await startLocalMcpHttpServer(
        config.sbrsMcpBin,
        profile,
        DEFAULT_MCP_HTTP_LISTEN,
        config.workspaceDir,
      );
      toast.style = Toast.Style.Success;
      toast.title = "sbrs-mcp HTTP server started";
      toast.message = started.logLine;
      await refreshStatus();
    } catch (error) {
      toast.style = Toast.Style.Failure;
      toast.title = error instanceof SbrsError ? error.title : "Could not start sbrs-mcp";
      toast.message = error instanceof Error ? error.message : String(error);
    }
  };

  const handleInstallClient = async (clientId: string) => {
    const toast = await showToast({
      style: Toast.Style.Animated,
      title: `Registering sbrs-mcp with ${clientId}`,
    });
    const serverArg = profile === "dev" ? "cdp" : profile;
    const args =
      profile === "dev"
        ? ["install", clientId, "--only", "dev"]
        : ["install", clientId, "--server", serverArg];
    try {
      const res = await runBinary(config.sbrsMcpBin, args, { cwd: config.workspaceDir });
      toast.style = Toast.Style.Success;
      toast.title = `Registered with ${clientId}`;
      toast.message = res.stdout.trim().split("\n")[0] ?? clientId;
      await refreshStatus();
    } catch (error) {
      toast.style = Toast.Style.Failure;
      toast.title = error instanceof SbrsError ? error.title : `Failed to register ${clientId}`;
      toast.message = error instanceof Error ? error.message : String(error);
    }
  };

  const handleCopyPrintConfig = async (clientId: string) => {
    const serverArg = profile === "dev" ? "cdp" : profile;
    const args =
      profile === "dev"
        ? ["install", clientId, "--only", "dev", "--print"]
        : ["install", clientId, "--server", serverArg, "--print"];
    try {
      const res = await runBinary(config.sbrsMcpBin, args, { cwd: config.workspaceDir });
      await Clipboard.copy(res.stdout.trim());
      await showToast({
        style: Toast.Style.Success,
        title: `Copied ${clientId} preview`,
      });
    } catch (error) {
      await showToast({
        style: Toast.Style.Failure,
        title: "Failed to generate preview",
        message: error instanceof Error ? error.message : String(error),
      });
    }
  };

  const selectedProfileMeta = MCP_SERVER_PROFILES.find((item) => item.id === profile);

  return (
    <List
      isLoading={isLoading}
      searchBarPlaceholder="Filter MCP clients or config templates"
      searchBarAccessory={
        <List.Dropdown
          tooltip="MCP Server Profile"
          value={profile}
          onChange={(value) => setProfile(value as McpServerProfile)}
        >
          {MCP_SERVER_PROFILES.map((item) => (
            <List.Dropdown.Item key={item.id} value={item.id} title={item.title} />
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
              <Action title="Retry" icon={Icon.ArrowClockwise} onAction={refreshStatus} />
              <Action
                title="Open Extension Preferences"
                icon={Icon.Gear}
                onAction={openExtensionPreferences}
              />
            </ActionPanel>
          }
        />
      ) : null}

      {!errorState ? (
        <List.Section title="Local Server Status">
          <List.Item
            icon={
              httpProbe?.reachable
                ? { source: Icon.CheckCircle, tintColor: Color.Green }
                : { source: Icon.Circle, tintColor: Color.SecondaryText }
            }
            title="sbrs-mcp Streamable HTTP Server"
            subtitle={httpProbe?.detail ?? `Default endpoint http://${DEFAULT_MCP_HTTP_LISTEN}/mcp`}
            accessories={[
              ...(versionText ? [{ text: versionText }] : []),
              {
                tag: {
                  value: httpProbe?.reachable ? "Listening" : "Stopped",
                  color: httpProbe?.reachable ? Color.Green : Color.SecondaryText,
                },
              },
            ]}
            actions={
              <ActionPanel>
                {!httpProbe?.reachable ? (
                  <Action
                    title={`Start HTTP Server (${profile})`}
                    icon={Icon.Play}
                    onAction={handleStartHttpServer}
                  />
                ) : null}
                <Action
                  title="Refresh Status"
                  icon={Icon.ArrowClockwise}
                  onAction={refreshStatus}
                />
                <Action.CopyToClipboard
                  title="Copy HTTP Endpoint URL"
                  content={`http://${DEFAULT_MCP_HTTP_LISTEN}/mcp`}
                />
                <Action.CopyToClipboard
                  title="Copy Start Command"
                  content={`${config.sbrsMcpBin} --server ${profile} --listen ${DEFAULT_MCP_HTTP_LISTEN}`}
                />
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

      {!errorState ? (
        <List.Section
          title="Quick Client JSON Configs"
          subtitle={selectedProfileMeta?.summary}
        >
          {QUICK_CONFIG_CLIENTS.map((target) => {
            const jsonSnippet = buildMcpClientConfigJson({
              clientId: target.id,
              sbrsMcpBin: config.sbrsMcpBin,
              serverProfile: profile,
              outputDir: defaultOutputDir,
            });
            const serverFlag = profile === "dev" ? "--only dev" : `--server ${profile}`;
            const installCmd = `${config.sbrsMcpBin} install ${target.installId} ${serverFlag}`;
            return (
              <List.Item
                key={target.id}
                icon={Icon.CodeBlock}
                title={target.title}
                subtitle={target.note}
                accessories={[{ tag: profile.toUpperCase() }]}
                actions={
                  <ActionPanel>
                    <Action.CopyToClipboard title="Copy Config JSON" content={jsonSnippet} />
                    <Action
                      title="View Config JSON"
                      icon={Icon.Eye}
                      onAction={() =>
                        push(
                          <ConfigSnippetDetail
                            title={target.title}
                            jsonSnippet={jsonSnippet}
                            installCmd={installCmd}
                            note={target.note}
                          />,
                        )
                      }
                    />
                    <Action
                      title={`Register via sbrs-mcp install ${target.installId}`}
                      icon={Icon.Download}
                      onAction={() => {
                        handleInstallClient(target.installId).catch((err: unknown) => {
                          showToast({
                            style: Toast.Style.Failure,
                            title: `Failed to install into ${target.title}`,
                            message: err instanceof Error ? err.message : String(err),
                          }).catch((toastErr: unknown) => console.error(toastErr));
                        });
                      }}
                    />
                    <Action.CopyToClipboard title="Copy Install Command" content={installCmd} />
                  </ActionPanel>
                }
              />
            );
          })}
        </List.Section>
      ) : null}

      {!errorState && clients.length > 0 ? (
        <List.Section title={`Detected MCP Clients (${clients.length})`}>
          {clients.map((client) => {
            const isRegistered =
              client.registered.length > 0 && !client.registered.includes("user: none");
            return (
              <List.Item
                key={client.id}
                icon={
                  isRegistered
                    ? { source: Icon.CheckCircle, tintColor: Color.Green }
                    : client.configFound
                      ? { source: Icon.Plug, tintColor: Color.Blue }
                      : { source: Icon.Plug, tintColor: Color.SecondaryText }
                }
                title={client.title}
                subtitle={client.configPath ?? "Not supported on this OS"}
                accessories={[
                  {
                    tag: {
                      value: isRegistered
                        ? "Registered"
                        : client.configFound
                          ? "Config Found"
                          : "Not Configured",
                      color: isRegistered
                        ? Color.Green
                        : client.configFound
                          ? Color.Blue
                          : Color.SecondaryText,
                    },
                  },
                ]}
                actions={
                  <ActionPanel>
                    <Action
                      title={`Install into ${client.title}`}
                      icon={Icon.Download}
                      onAction={() => {
                        handleInstallClient(client.id).catch((err: unknown) => {
                          showToast({
                            style: Toast.Style.Failure,
                            title: `Failed to install into ${client.title}`,
                            message: err instanceof Error ? err.message : String(err),
                          }).catch((toastErr: unknown) => console.error(toastErr));
                        });
                      }}
                    />
                    <Action
                      title="Copy Dry-Run Config Preview"
                      icon={Icon.Clipboard}
                      onAction={() => {
                        handleCopyPrintConfig(client.id).catch((err: unknown) => {
                          showToast({
                            style: Toast.Style.Failure,
                            title: `Failed to copy ${client.title} preview`,
                            message: err instanceof Error ? err.message : String(err),
                          }).catch((toastErr: unknown) => console.error(toastErr));
                        });
                      }}
                    />
                    {client.configPath && client.configFound ? (
                      <Action.ShowInFinder title="Reveal Config in Finder" path={client.configPath} />
                    ) : null}
                    {client.docsUrl ? (
                      <Action.OpenInBrowser title="Open Client MCP Docs" url={client.docsUrl} />
                    ) : null}
                    <Action title="Refresh Clients" icon={Icon.ArrowClockwise} onAction={refreshStatus} />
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

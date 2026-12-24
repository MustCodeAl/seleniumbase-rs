import {
  Action,
  ActionPanel,
  Color,
  Icon,
  List,
  openExtensionPreferences,
  showToast,
  Toast,
} from "@raycast/api";
import { useCallback, useEffect, useState } from "react";
import { loadExtensionConfig } from "./lib/preferences";
import {
  type ArtifactCategory,
  formatBytes,
  type LogArtifact,
  readArtifactPreview,
  scanLatestLogs,
} from "./lib/sbrs";

const CATEGORY_FILTERS: readonly { id: "all" | ArtifactCategory; title: string }[] = [
  { id: "all", title: "All Artifacts" },
  { id: "screenshot", title: "Screenshots" },
  { id: "page_source", title: "Page Source (HTML)" },
  { id: "console_log", title: "Console & Text Logs" },
  { id: "har", title: "HAR Network Captures" },
  { id: "json", title: "JSON Data" },
  { id: "video", title: "Videos" },
];

function iconForCategory(category: ArtifactCategory): { source: Icon; tintColor: Color } {
  switch (category) {
    case "screenshot":
      return { source: Icon.Image, tintColor: Color.Purple };
    case "page_source":
      return { source: Icon.Code, tintColor: Color.Orange };
    case "har":
      return { source: Icon.Network, tintColor: Color.Blue };
    case "console_log":
      return { source: Icon.Terminal, tintColor: Color.Yellow };
    case "json":
      return { source: Icon.Document, tintColor: Color.Green };
    case "video":
      return { source: Icon.Video, tintColor: Color.Magenta };
    default:
      return { source: Icon.Finder, tintColor: Color.SecondaryText };
  }
}

function labelForCategory(category: ArtifactCategory): string {
  switch (category) {
    case "screenshot":
      return "Screenshot";
    case "page_source":
      return "HTML";
    case "har":
      return "HAR";
    case "console_log":
      return "Log";
    case "json":
      return "JSON";
    case "video":
      return "Video";
    default:
      return "File";
  }
}

function ArtifactDetailPane(props: { artifact: LogArtifact }) {
  const { artifact } = props;
  const [preview, setPreview] = useState<string | undefined>(undefined);
  const [loadingPreview, setLoadingPreview] = useState(false);

  useEffect(() => {
    let cancelled = false;
    if (artifact.category === "screenshot" || artifact.category === "video" || artifact.category === "other") {
      setPreview(undefined);
      setLoadingPreview(false);
      return;
    }
    setLoadingPreview(true);
    readArtifactPreview(artifact)
      .then((content) => {
        if (!cancelled) {
          setPreview(content);
          setLoadingPreview(false);
        }
      })
      .catch((err: unknown) => {
        if (!cancelled) {
          setPreview(undefined);
          setLoadingPreview(false);
        }
        showToast({
          style: Toast.Style.Failure,
          title: "Could not read artifact preview",
          message: err instanceof Error ? err.message : String(err),
        }).catch((toastErr: unknown) => console.error(toastErr));
      });
    return () => {
      cancelled = true;
    };
  }, [artifact]);

  const modifiedText = new Date(artifact.modifiedAtMs).toLocaleString();
  let markdown: string;
  if (artifact.category === "screenshot") {
    const fileUrl = `file://${encodeURI(artifact.path)}`;
    markdown = `![${artifact.fileName}](${fileUrl})`;
  } else if (loadingPreview) {
    markdown = "_Loading artifact preview..._";
  } else if (preview !== undefined) {
    const lang =
      artifact.category === "page_source"
        ? "html"
        : artifact.category === "har" || artifact.category === "json"
          ? "json"
          : "text";
    markdown = ["```" + lang, preview, "```"].join("\n");
  } else {
    markdown = `Use **Toggle Quick Look** or **Reveal in Finder** to inspect \`${artifact.fileName}\`.`;
  }

  return (
    <List.Item.Detail
      isLoading={loadingPreview}
      markdown={markdown}
      metadata={
        <List.Item.Detail.Metadata>
          <List.Item.Detail.Metadata.Label title="Test Directory" text={artifact.testCase} />
          <List.Item.Detail.Metadata.Label title="Type" text={labelForCategory(artifact.category)} />
          <List.Item.Detail.Metadata.Label title="Size" text={formatBytes(artifact.sizeBytes)} />
          <List.Item.Detail.Metadata.Label title="Modified" text={modifiedText} />
          <List.Item.Detail.Metadata.Label title="Path" text={artifact.path} />
        </List.Item.Detail.Metadata>
      }
    />
  );
}

export default function InspectLogsCommand() {
  const config = loadExtensionConfig();
  const [logsDir, setLogsDir] = useState<string>("");
  const [dirExists, setDirExists] = useState(false);
  const [artifacts, setArtifacts] = useState<LogArtifact[]>([]);
  const [categoryFilter, setCategoryFilter] = useState<"all" | ArtifactCategory>("all");
  const [isLoading, setIsLoading] = useState(true);
  const [errorMessage, setErrorMessage] = useState<string | undefined>(undefined);

  const loadArtifacts = useCallback(async () => {
    setIsLoading(true);
    setErrorMessage(undefined);
    try {
      const scan = await scanLatestLogs(config.workspaceDir);
      setLogsDir(scan.logsDir);
      setDirExists(scan.exists);
      setArtifacts(scan.artifacts);
    } catch (error) {
      const msg = error instanceof Error ? error.message : String(error);
      setErrorMessage(msg);
      await showToast({
        style: Toast.Style.Failure,
        title: "Could not read latest_logs",
        message: msg,
      });
    } finally {
      setIsLoading(false);
    }
  }, [config.workspaceDir]);

  useEffect(() => {
    loadArtifacts().catch((err: unknown) => {
      showToast({
        style: Toast.Style.Failure,
        title: "Could not load artifacts",
        message: err instanceof Error ? err.message : String(err),
      }).catch((toastErr: unknown) => console.error(toastErr));
    });
  }, [loadArtifacts]);

  const visibleArtifacts = artifacts.filter((item) =>
    categoryFilter === "all" ? true : item.category === categoryFilter,
  );

  const grouped = new Map<string, LogArtifact[]>();
  for (const artifact of visibleArtifacts) {
    const bucket = grouped.get(artifact.testCase);
    if (bucket) {
      bucket.push(artifact);
    } else {
      grouped.set(artifact.testCase, [artifact]);
    }
  }

  return (
    <List
      isLoading={isLoading}
      isShowingDetail={visibleArtifacts.length > 0}
      searchBarPlaceholder="Filter artifacts by test case or filename"
      searchBarAccessory={
        <List.Dropdown
          tooltip="Artifact Category"
          value={categoryFilter}
          onChange={(value) => setCategoryFilter(value as "all" | ArtifactCategory)}
        >
          {CATEGORY_FILTERS.map((item) => (
            <List.Dropdown.Item key={item.id} value={item.id} title={item.title} />
          ))}
        </List.Dropdown>
      }
    >
      {errorMessage ? (
        <List.EmptyView
          icon={{ source: Icon.ExclamationMark, tintColor: Color.Red }}
          title="Failed to inspect latest_logs"
          description={errorMessage}
          actions={
            <ActionPanel>
              <Action title="Retry" icon={Icon.ArrowClockwise} onAction={loadArtifacts} />
              <Action
                title="Open Extension Preferences"
                icon={Icon.Gear}
                onAction={openExtensionPreferences}
              />
            </ActionPanel>
          }
        />
      ) : null}

      {!errorStateIsEmpty(errorMessage, isLoading, dirExists, visibleArtifacts.length) ? null : !dirExists ? (
        <List.EmptyView
          icon={Icon.Folder}
          title="No latest_logs directory found"
          description={`Expected failure artifacts under ${logsDir || config.workspaceDir}. Run a test or update Default Workspace Directory in preferences.`}
          actions={
            <ActionPanel>
              <Action title="Refresh" icon={Icon.ArrowClockwise} onAction={loadArtifacts} />
              <Action
                title="Open Extension Preferences"
                icon={Icon.Gear}
                onAction={openExtensionPreferences}
              />
              <Action.ShowInFinder title="Open Workspace in Finder" path={config.workspaceDir} />
            </ActionPanel>
          }
        />
      ) : (
        <List.EmptyView
          icon={Icon.CheckCircle}
          title="No matching artifacts in latest_logs"
          description={
            categoryFilter === "all"
              ? `${logsDir} currently contains no failure artifacts.`
              : `No ${categoryFilter.replace("_", " ")} artifacts found inside ${logsDir}.`
          }
          actions={
            <ActionPanel>
              <Action title="Refresh" icon={Icon.ArrowClockwise} onAction={loadArtifacts} />
              <Action.ShowInFinder title="Open latest_logs in Finder" path={logsDir} />
              <Action.CopyToClipboard title="Copy latest_logs Path" content={logsDir} />
            </ActionPanel>
          }
        />
      )}

      {[...grouped.entries()].map(([testCase, items]) => (
        <List.Section key={testCase} title={testCase} subtitle={`${items.length} files`}>
          {items.map((artifact) => (
            <List.Item
              key={artifact.id}
              icon={iconForCategory(artifact.category)}
              title={artifact.fileName}
              subtitle={formatBytes(artifact.sizeBytes)}
              quickLook={{ path: artifact.path, name: artifact.fileName }}
              detail={<ArtifactDetailPane artifact={artifact} />}
              actions={
                <ActionPanel>
                  <Action.ToggleQuickLook title="Quick Look Artifact" />
                  <Action.ShowInFinder title="Reveal in Finder" path={artifact.path} />
                  <Action.CopyToClipboard title="Copy File Path" content={artifact.path} />
                  <Action.Open title="Open in Default App" target={artifact.path} />
                  <Action.ShowInFinder title="Reveal latest_logs Folder" path={logsDir} />
                  <Action title="Refresh Artifacts" icon={Icon.ArrowClockwise} onAction={loadArtifacts} />
                </ActionPanel>
              }
            />
          ))}
        </List.Section>
      ))}
    </List>
  );
}

function errorStateIsEmpty(
  errorMessage: string | undefined,
  isLoading: boolean,
  dirExists: boolean,
  visibleCount: number,
): boolean {
  if (errorMessage || isLoading) {
    return false;
  }
  return !dirExists || visibleCount === 0;
}

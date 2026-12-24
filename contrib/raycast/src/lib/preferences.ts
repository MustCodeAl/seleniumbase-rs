import { getPreferenceValues } from "@raycast/api";
import {
  type ExtensionPreferences,
  type ProxyPresetId,
  resolveBinaryPaths,
  resolveWorkspaceDirectory,
} from "./sbrs";

export interface ResolvedExtensionConfig {
  sbrsBin: string;
  sbrsMcpBin: string;
  workspaceDir: string;
  defaultProxyPreset: ProxyPresetId;
}

export function loadExtensionConfig(): ResolvedExtensionConfig {
  const raw = getPreferenceValues<ExtensionPreferences>();
  const binaries = resolveBinaryPaths(raw);
  const workspaceDir = resolveWorkspaceDirectory(raw.defaultWorkspace);
  const preset = normalizeProxyPreset(raw.defaultProxyPreset);

  return {
    sbrsBin: binaries.sbrsBin,
    sbrsMcpBin: binaries.sbrsMcpBin,
    workspaceDir,
    defaultProxyPreset: preset,
  };
}

function normalizeProxyPreset(value: string | undefined): ProxyPresetId {
  if (
    value === "burp" ||
    value === "zap" ||
    value === "mitmproxy" ||
    value === "charles" ||
    value === "proxyman" ||
    value === "custom"
  ) {
    return value;
  }
  return "none";
}

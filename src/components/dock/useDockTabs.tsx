import type { PluginCrash } from "../../app/pluginHealth";
import type { PluginSurfacesPort } from "../../app/usePluginSurfaces";
import type { Workspace } from "../../domain/deck";
import type { HostLoggerPort } from "../../presentation/hostPorts";
import { externalPluginUrl } from "../../plugins/external/url";
import type { Contribution } from "../../plugins/registries/contributions";
import { errorMessage, type DockTabContribution } from "@keepdeck/plugin-api";
import { ErrorBoundary } from "../../ui/ErrorBoundary";
import { PluginFailurePanel } from "./PluginFailurePanel";
import type { DockTabItem } from "./DockPanel";

/**
 * Turn the plugin registry's dock-tab contributions into the panel's tab list.
 *
 * Everything about a tab that is a POLICY rather than a rendering decision
 * lives here: which crashes badge a tab, which crashes replace its content,
 * and how each tier is mounted — a built-in as a trusted component behind an
 * error boundary, an external one as its own document at its own origin. The
 * panel below only switches between whatever it is handed; the composition
 * root above only passes the result on.
 *
 * Called lazily on the first reveal in this workspace.
 */
export function buildDockTabs({
  host,
  logger,
  contributions,
  crashes,
  workspace,
  selectedPaneId,
  onOpenPreview,
}: {
  /** What the tabs report a crash through and hand their plugin the
   * workspace with. */
  host: Pick<PluginSurfacesPort, "reportCrash" | "workspaceSnapshot">;
  logger: HostLoggerPort;
  contributions: readonly Contribution<DockTabContribution>[];
  crashes: readonly PluginCrash[];
  /** The active workspace, or null when there is none. */
  workspace: Workspace | null;
  selectedPaneId: string | null;
  onOpenPreview(): void;
}): DockTabItem[] {
  if (!workspace) return [];
  return contributions.map((c) => {
    // Any crash badges every tab of the plugin, but the failure panel REPLACES
    // content only where the crash lives: this tab's own crash, or an
    // overlay's (shared, tab-less infrastructure — the plugin's tabs are the
    // only place its panel can live). A SIBLING tab's crash leaves this tab's
    // healthy content alone.
    const pluginCrashList = crashes.filter(
      (crash) => crash.pluginId === c.pluginId,
    );
    const panelCrashes = pluginCrashList.filter(
      (crash) =>
        crash.surfaceKind === "overlay" ||
        (crash.surfaceKind === "tab" && crash.surfaceId === c.entry.id),
    );
    return {
      id: `${c.pluginId}:${c.entry.id}`,
      label: c.entry.label,
      alert: pluginCrashList.length > 0,
      detachable: !panelCrashes.length && "Component" in c.entry && c.entry.detachable === true,
      element:
        panelCrashes.length > 0 ? (
          <PluginFailurePanel
            pluginId={c.pluginId}
            label={c.entry.label}
            crashes={panelCrashes}
          />
        ) : "Component" in c.entry ? (
          // Built-in tier: a trusted React component in the host tree.
          <ErrorBoundary
            label={c.entry.label}
            onError={(e) => {
              logger.error(
                `web:plugin:${c.pluginId}`,
                `dock tab "${c.entry.id}" crashed: ${errorMessage(e)}`,
              );
              host.reportCrash(c.pluginId, "tab", c.entry.id, e);
            }}
          >
            <c.entry.Component
              workspace={host.workspaceSnapshot(workspace)}
              selectedPaneId={selectedPaneId}
              onOpenPreview={c.entry.detachable ? onOpenPreview : undefined}
            />
          </ErrorBoundary>
        ) : (
          // External tier: the plugin's own document at its own kdplugin://<id>
          // origin. allow-same-origin lets it load its own scripts/assets under
          // that origin (per-plugin CSP still bounds its network); the origin —
          // cross-origin to the host — is the isolation boundary, so it can't
          // reach the host or other plugins.
          <iframe
            className="dock__plugin-frame"
            title={c.entry.label}
            sandbox="allow-scripts allow-same-origin"
            src={externalPluginUrl(c.pluginId, c.entry.iframe)}
          />
        ),
    };
  });
}

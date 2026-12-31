import { memo, useLayoutEffect, useState, useSyncExternalStore } from "react";
import type { WorkspaceSnapshot } from "@keepdeck/plugin-api";
import { TerminalRetentionContext } from "../../app/runtimeContext";
import type { PluginCrash } from "../../app/pluginHealth";
import type { PluginViews, Renderer, ViewRegistration } from "../../app/pluginViews";
import { dockPresentation } from "../../presentation/dock";
import { ErrorBoundary } from "../../ui/ErrorBoundary";
import { PluginFailurePanel } from "./PluginFailurePanel";

export interface DockViews {
  owner: PluginViews;
  previewOwner?: string | null;
  contributions: readonly ViewRegistration[];
  crashes: readonly PluginCrash[];
  instance: string;
  snapshot(): WorkspaceSnapshot;
  selectedPaneId: string | null;
  openTeamId: string | null;
  onOpenPreview(): void;
}

// Mount after the first visible assignment of this visit to the workspace.
// Returning to one tool must not reload another tool's hidden document.
const ViewBody = memo(function ViewBody({ renderer, shown }: { renderer: Renderer; shown: boolean }) {
  const [visited, setVisited] = useState(false);
  useLayoutEffect(() => {
    if (shown) setVisited(true);
  }, [shown]);
  const { registration: { pluginId, entry }, content } = renderer;
  if (!visited) return null;
  if ("crash" in content) {
    return <PluginFailurePanel pluginId={pluginId} label={entry.label} crashes={[content.crash]} />;
  }
  return <Mounted renderer={renderer} />;
});

const Mounted = memo(function Mounted({ renderer }: { renderer: Renderer }) {
  const { registration: { entry }, content } = renderer;
  if ("crash" in content) return null;
  return (
    <ErrorBoundary label={entry.label} onError={content.fail}>
      <TerminalRetentionContext.Provider value={content.terminals}>
        <content.Component />
      </TerminalRetentionContext.Provider>
    </ErrorBoundary>
  );
});

export function useDockTabs(
  { owner, previewOwner, contributions, crashes, instance, snapshot, selectedPaneId, openTeamId, onOpenPreview }: DockViews,
  controls: Omit<Parameters<typeof dockPresentation>[0], "tabs">,
) {
  const renderers = useSyncExternalStore(owner.subscribe, owner.getSnapshot);
  const tabs = contributions.map((registration) => {
    const { pluginId, entry } = registration;
    const { renderer, overlays, failed } = owner.stateFor(registration, instance, crashes, renderers);
    return {
      pluginId,
      id: `${pluginId}:${entry.id}`,
      registration,
      label: entry.label,
      alert: failed,
      detachable: !failed && entry.detachable === true,
      renderer,
      overlays,
    };
  });
  const result = dockPresentation({ tabs, ...controls, previewOwner });
  const { selected, place, interactive } = result;
  const registration = selected?.alert ? undefined : selected?.registration;
  useLayoutEffect(() => {
    owner.present(registration && place !== "hidden" ? {
      registration,
      facts: { place, workspace: snapshot(), selectedPaneId, openTeamId, interactive },
      onOpenPreview,
    } : null);
  }, [owner, registration, place, snapshot, selectedPaneId, openTeamId, interactive, onOpenPreview]);

  const items = tabs.map(({ renderer, overlays, ...tab }) => ({
    ...tab,
    element: overlays.length
      ? <PluginFailurePanel pluginId={tab.registration.pluginId} label={tab.label} crashes={overlays} />
      : renderer && <ViewBody key={renderer.key} renderer={renderer}
          shown={place !== "hidden" && selected?.registration === tab.registration} />,
  }));
  return { ...result, items };
}

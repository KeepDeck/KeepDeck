import { memo, useLayoutEffect, useSyncExternalStore } from "react";
import type { WorkspaceSnapshot } from "@keepdeck/plugin-api";
import type { PluginCrash } from "../../app/pluginHealth";
import type { PluginViews, Renderer, ViewRegistration } from "../../app/pluginViews";
import { ErrorBoundary } from "../../ui/ErrorBoundary";
import { PluginFailurePanel } from "./PluginFailurePanel";
import type { DockTabItem } from "./DockPanel";

export interface DockViews {
  owner: PluginViews;
  contributions: readonly ViewRegistration[];
  crashes: readonly PluginCrash[];
  workspace: WorkspaceSnapshot;
  selectedPaneId: string | null;
  onOpenPreview(): void;
}

// Keep mounted tools independent of unrelated renders of the app shell.
const ViewBody = memo(function ViewBody({ renderer }: { renderer: Renderer }) {
  const { registration: { pluginId, entry }, content } = renderer;
  if ("crash" in content) {
    return <PluginFailurePanel pluginId={pluginId} label={entry.label} crashes={[content.crash]} />;
  }
  return (
    <ErrorBoundary label={entry.label} onError={content.fail}>
      <content.Component />
    </ErrorBoundary>
  );
});

export function useDockTabs(
  { owner, contributions, crashes, workspace, selectedPaneId, onOpenPreview }: DockViews,
  activeTab: string | null,
  windowTab: string | undefined,
  visible: boolean,
  blocked: boolean,
): DockTabItem[] {
  const renderers = useSyncExternalStore(owner.subscribe, owner.getSnapshot);
  const tabs = contributions.map((registration) => {
    const { pluginId, entry } = registration;
    const renderer = renderers.find((r) =>
      r.registration === registration && r.workspace === workspace.instance);
    const overlays = crashes.filter((c) => c.pluginId === pluginId && c.surfaceKind === "overlay");
    const failed = overlays.length > 0 || !!renderer && "crash" in renderer.content;
    return {
      id: `${pluginId}:${entry.id}`,
      registration,
      label: entry.label,
      alert: failed,
      detachable: !failed && entry.detachable === true,
      element: overlays.length
        ? <PluginFailurePanel pluginId={pluginId} label={entry.label} crashes={overlays} />
        : renderer && <ViewBody key={renderer.key} renderer={renderer} />,
    };
  });
  const selected = tabs.find((tab) => tab.id === activeTab) ?? tabs[0];
  const registration = selected?.alert ? undefined : selected?.registration;
  const place = visible ? "panel" : windowTab && windowTab === selected?.id ? "window" : null;
  useLayoutEffect(() => {
    owner.present(registration && place ? {
      registration,
      facts: { place, workspace, selectedPaneId, interactive: !blocked },
      onOpenPreview,
    } : null);
  }, [owner, registration, place, workspace, selectedPaneId, blocked, onOpenPreview]);
  return tabs;
}

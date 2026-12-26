import type { DockDisplay } from "./layering";

export function dockCloseFailure(empty: boolean) {
  return {
    title: "Couldn't close the tool window",
    message: empty
      ? "The previous tool window is empty. Choose Close previous window in Tools to try again."
      : "The tool is still open in its window. Try closing it again.",
  };
}

interface Choice {
  pluginId: string;
  id: string;
  registration: object;
  detachable: boolean;
  alert: boolean;
}

/** A remembered selection can outlive a plugin. An explicit request, in
 * contrast, names one exact registration and can never fall back. */
export function dockPresentation<T extends Choice>(input: {
  tabs: readonly T[];
  remembered: string | null;
  request?: object;
  target?: { tab: string; registration?: object } | null;
  pending?: { tab: string; registration?: object } | null;
  pinned: boolean;
  preview: boolean;
  expanded: boolean;
  blocked: boolean;
  previewOwner?: string | null;
}) {
  const { tabs, remembered, request, target, pinned, preview, expanded, blocked } = input;
  const requested = request && tabs.find((tab) => tab.registration === request && !tab.alert);
  const selected = requested ?? tabs.find((tab) => tab.id === remembered) ?? tabs[0];
  const detached = !!target && !!selected?.detachable && selected.id === target.tab &&
    selected.registration === target.registration;
  const panel = !!selected && !detached && (pinned || preview || !!requested);
  const cancel = !!input.pending && (!panel || !selected?.detachable ||
    selected.registration !== input.pending.registration || selected.id !== input.pending.tab);
  const display: DockDisplay = panel ? (expanded ? "expanded" : "panel") : "hidden";
  const place = detached ? "window" : panel ? "panel" : "hidden";
  const interactive = place !== "hidden" && (!blocked || (detached && selected.pluginId === input.previewOwner));
  return {
    selected,
    display,
    panel,
    place,
    interactive,
    closeWindow: cancel || (!!target && !detached),
    focus: requested && interactive ? place : null,
    reveal: !!requested,
    tools: detached ? "return" : panel ? "close" : "pin",
  } as const;
}

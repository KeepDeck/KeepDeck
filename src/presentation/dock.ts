import type { DockDisplay } from "./layering";

interface Choice {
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
  pinned: boolean;
  preview: boolean;
  expanded: boolean;
  blocked: boolean;
}) {
  const { tabs, remembered, request, target, pinned, preview, expanded, blocked } = input;
  const requested = request && tabs.find((tab) => tab.registration === request && !tab.alert);
  const selected = requested ?? tabs.find((tab) => tab.id === remembered) ?? tabs[0];
  const detached = !!target && !!selected?.detachable && selected.id === target.tab &&
    selected.registration === target.registration;
  const panel = !!selected && !detached && (pinned || preview || !!requested);
  const display: DockDisplay = panel ? (expanded ? "expanded" : "panel") : "hidden";
  const place = detached ? "window" : panel ? "panel" : "hidden";
  return {
    selected,
    display,
    panel,
    place,
    interactive: place !== "hidden" && !blocked,
    closeWindow: !!target && !detached,
    focus: requested && !blocked ? place : null,
    reveal: !!requested,
    tools: detached ? "return" : panel ? "close" : "pin",
  } as const;
}

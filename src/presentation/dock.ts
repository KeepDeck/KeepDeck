import type { DockDisplay } from "./layering";

export function dockCloseFailure(empty: boolean) {
  return {
    title: "Couldn't close the tool window",
    message: empty
      ? "The previous tool window is empty. Choose Close previous window in Tools to try again."
      : "The tool is still open in its window. Try closing it again.",
  };
}

/** Local to a workspace visit. The deck alone remembers the pin. */
export type DockMode = "normal" | "hidden" | "parked" | "manual";

/** A shortcut hides the pin until explicitly restored. After navigation,
 * returning to the edge restores it too. A manual unpinned panel waits
 * for an outside press, independently of the hover timers. */
export function dockHeld(mode: DockMode, pinned: boolean) {
  return mode === "manual" || (mode === "normal" && pinned);
}

export interface DockControls {
  toggle(): void;
  shortcut(): void;
  pin(): void;
  uncover(paneId: string): void;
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
  mode?: DockMode;
  preview: boolean;
  expanded: boolean;
  blocked: boolean;
  previewOwner?: string | null;
}) {
  const { tabs, remembered, request, target, pinned, preview, expanded, blocked } = input;
  const requested = request && tabs.find((tab) => tab.registration === request && !tab.alert);
  // An explicit Window gesture owns its exact tab until the window returns.
  // A remembered plugin may register later while that tab is still opening.
  const window = target ?? input.pending;
  const temporary = window && tabs.find(tab => tab.detachable && !tab.alert &&
    tab.id === window.tab && tab.registration === window.registration);
  const selected = requested ?? temporary ?? tabs.find((tab) => tab.id === remembered) ?? tabs[0];
  const detached = !!target && !!selected?.detachable && selected.id === target.tab &&
    selected.registration === target.registration;
  const mode = input.mode ?? "normal";
  const shown = dockHeld(mode, pinned) || preview || !!requested;
  const panel = !!selected && !detached && shown;
  const canAct = !!selected && !blocked && !input.pending;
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
    tools: detached ? "return" : panel ? "close" : pinned ? "restore" : "pin",
    shortcut: !canAct ? null : detached ? "focus" : panel ? "hide" : "show",
    pin: !canAct || detached ? null : !pinned ? "pin" :
      !panel ? "open-unpinned" : mode === "hidden" ? "restore" : "unpin",
    pinShown: pinned && mode !== "hidden",
  } as const;
}

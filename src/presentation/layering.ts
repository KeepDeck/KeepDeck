/**
 * What is painted over what, decided once.
 *
 * The composition root answered this with five expressions inline and then
 * answered it again for the notification probe, copying the same facts into
 * a ref by hand — the sync held by discipline, and a fourth layer would have
 * had to be added in both places or the probe would lie: a system banner
 * over a pane a dialog covers, or silence over one nothing covers. The
 * knowledge of z-order lived in comments beside the copies. It lives here,
 * as the one function both the render and the probe read.
 *
 * Z-ORDER, the part that is not obvious from the flags:
 *
 * - Making a workspace has two shapes and only one is a modal layer. The
 *   CREATE form rides a ModalOverlay portaled over the whole window; the
 *   welcome screen (no workspace, its confirm step included) renders in the
 *   deck overlay at z 10 and covers neither the top bar nor the strip.
 *   Counting the latter made the modal flag claim a layer the user could tab
 *   straight past.
 * - What can paint OVER the Stats dialog is a transaction confirm, or the
 *   CREATE form — portaled after stats at the same z-index, so DOM order puts
 *   it on top. Deliberately NOT `modal`: that contains the stats dialog
 *   itself and would make its own branch always false. And NOT the
 *   welcome screen, which sits UNDER the portaled dialog.
 */
export type DockDisplay = "hidden" | "panel" | "expanded";

export interface LayeringInput {
  /** The CREATE form is on screen over the deck ([`deckPresence`]). The
   * welcome screen is not this: no form paints over it. */
  formOpen: boolean;
  /** A transaction is stacked over the app: an agent dialog, a close
   * confirm, a fork, a team, an error, a frozen notice. */
  dialogOpen: boolean;
  /** The dialog router has one of its own open: settings, statistics,
   * skills, artifacts. */
  anyDialogOpen: boolean;
  statsOpen: boolean;
  statsTab: string | null;
  tasksOpen: boolean;
  /** The dock is visible over the stage. */
  dock: DockDisplay;
  /** A plugin overlay says it is painted over the whole window — a
   * full-window peek (`ui.setOverlayCovers`). */
  overlayOwners: readonly string[];
}

export interface WindowLayering {
  /** A modal layer is up: the CREATE form, a transaction, a router dialog,
   * or a plugin overlay covering the window. */
  modal: boolean;
  /** A detached tool can drive its own preview only when nothing else blocks input. */
  previewOwner: string | null;
  /** The floating dock is over the panes. */
  dockCovers: boolean;
  /** The panes may take keyboard focus: nothing modal, the dock does not fill the stage. */
  panesInteractive: boolean;
  stats: {
    open: boolean;
    tab: string | null;
    /** Something is painted over the stats dialog — see the z-order note. */
    covered: boolean;
  };
  /** The Tasks dialog, covered by what covers any router dialog. */
  tasks: { open: boolean; covered: boolean };
}

/**
 * Whether a deep link into the stats dialog is already on screen: the dialog
 * open, nothing painted over it, and the tab the link names — when it names
 * one — the tab shown. The probe's stats branch, as a function the matrix can
 * ask; the historical mistake it pins is reading "covered" as `modal`, which
 * contains the stats dialog itself and silences the branch for good.
 */
export function statsDeepLinkOnScreen(
  stats: WindowLayering["stats"],
  tab: string | undefined,
): boolean {
  return stats.open && !stats.covered && (tab === undefined || stats.tab === tab);
}

/** Whether the Tasks dialog shows the person this workspace's board: open,
 * nothing painted over it, and the workspace the active one — the dialog
 * shows the active workspace's boards. */
export function tasksBoardOnScreen(
  tasks: WindowLayering["tasks"],
  workspaceId: string,
  activeId: string | null,
): boolean {
  return tasks.open && !tasks.covered && workspaceId === activeId;
}

export function layering(input: LayeringInput): WindowLayering {
  // A covering overlay is a modal layer to everything that asks: hotkeys
  // pause, the doors close, a pane behind it is not on screen. It used to be
  // invisible here — a full-window diff had ⌘-hotkeys firing through it and
  // banners for the panes under it suppressed as if they were visible.
  const dialog = input.formOpen || input.dialogOpen || input.anyDialogOpen;
  const modal = dialog || input.overlayOwners.length > 0;
  // What paints over a router dialog: a transaction, or the CREATE form
  // (see the z-order note) — never the router dialog itself.
  const dialogCovered = input.dialogOpen || input.formOpen;
  const dockCovers = input.dock !== "hidden";
  return {
    modal,
    previewOwner: !dialog && input.overlayOwners.length === 1 ? input.overlayOwners[0] : null,
    dockCovers,
    panesInteractive: !modal && input.dock !== "expanded",
    stats: {
      open: input.statsOpen,
      tab: input.statsTab,
      covered: dialogCovered,
    },
    tasks: { open: input.tasksOpen, covered: dialogCovered },
  };
}

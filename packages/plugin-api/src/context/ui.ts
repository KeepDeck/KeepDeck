import type { ComponentType } from "react";
import type { Disposable } from "./disposable.ts";
import type { WorkspaceRef, WorkspaceSnapshot } from "./snapshots.ts";

/**
 * UI contributions. This is the one module of the contract that knows React:
 * a plugin without UI never imports it.
 */
export interface PluginUi {
  /** Publish metadata. The host calls create on first display per workspace. */
  registerView(view: ViewContribution): Disposable;
  /** Contribute a RESIDENT overlay: the host keeps it mounted for the whole
   * time the plugin is active, independent of any dock or panel state —
   * invisible until it renders something. This is how plugin functionality
   * that must outlive chrome (the Files peek waiting for an open request)
   * lives entirely in the plugin while the host provides only the slot. */
  registerOverlay(overlay: OverlayContribution): Disposable;
  /** Show or hide one of this plugin's overlays. The two tiers START
   * differently — a Component overlay is visible from mount (it self-manages
   * by rendering nothing), an iframe overlay starts hidden (a full-window
   * frame can't render "nothing"; unhidden it would also swallow clicks) —
   * and this is the one switch that moves either. An id the manifest doesn't
   * DECLARE is refused like any contribution; a declared id that isn't
   * currently registered is an inert no-op. */
  setOverlayVisible(id: string, visible: boolean): void;
  /** Say that one of this plugin's overlays is painted over the whole window
   * right now — a full-window peek — or no longer is. The host treats a
   * covering overlay as a modal layer: the deck's hotkeys pause, and a pane
   * behind it is not "on screen" for a notification. Visibility is a
   * different fact (a Component overlay is visible while it renders
   * nothing); this one is what the person actually sees. Refused for an id
   * the manifest doesn't declare, like `setOverlayVisible`. */
  setOverlayCovers(id: string, covers: boolean): void;
  /** Contribute an icon action to the top bar's right cluster. */
  registerTopBarAction(action: TopBarActionContribution): Disposable;
  /** Contribute an icon action to every agent pane's header. FORWARD
   * SURFACE: wired through the contract and RPC but not yet rendered by the
   * host — a plausible pane-header contribution awaiting its first consumer. */
  registerPaneAction(action: PaneActionContribution): Disposable;
  /** The host's terminal view: shows one of this plugin's terminals
   * (`sessions.spawnTerminal`) where it is rendered in a panel, as the
   * host shows an agent's — selection, copy, find, links, scrolling are the
   * host's. The host draws the terminal below the page, through the view's
   * box: nothing between the view and the dock (its ancestors in the tab)
   * may paint a background over it. The dock is the one floating surface
   * the host cuts its paint under; rendered in any other (an overlay, a
   * peek, a settings section), the terminal stays under what that surface
   * paints. Built-in plugins only (absent in an iframe). */
  TerminalView?: ComponentType<TerminalViewProps>;
}

/** What a `TerminalView` shows, and how. */
export interface TerminalViewProps {
  /** One of this plugin's terminals (`PluginTerminalHandle.id`); another id
   * shows nothing. */
  terminal: string;
  /** The person's input through the view reaches the program. Off: the view
   * still selects, copies, finds, scrolls and opens links; nothing the
   * person does in it reaches the program. */
  input: boolean;
  /** Focus when mounted with input or when input turns on. Defaults to true.
   * Set false to let a dock view accept clicks without stealing focus. */
  autoFocus?: boolean;
  /** Where a relative path in the terminal opens from. */
  cwd: string;
}

/** A directory of the project a tab can offer: one of its folders, a team's
 * directory, or the one a pane stayed in. `id` names this attachment, not the
 * path: a folder detached and attached again has another. */
export interface ProjectPlace {
  readonly id: string;
  readonly cwd: string;
  /** The branch of a team's or a pane's directory. */
  readonly branch?: string;
}

/** Initial facts are always visible, even when a modal holds input. */
export interface VisibleView {
  place: "panel" | "window";
  interactive: boolean;
  workspace: WorkspaceSnapshot;
  selectedPaneId: string | null;
  /** The team open on the stage, or null at the team cards. Older hosts
   * omit this fact. Service access is determined by the host. */
  openTeamId?: string | null;
  /** The directories this plugin can offer in the project. Given to built-in
   * plugins that run the user's shell or read project files, and to Git. None stands in
   * for another: with several, the person chooses. */
  places?: readonly ProjectPlace[];
}

export type ViewFacts = VisibleView | { place: "hidden" };

/** Working state survives document detachment. Disposal ends this instance. */
export interface ViewInstance extends Disposable {
  readonly Component: ComponentType;
  update(facts: ViewFacts): void;
}

export interface ViewContribution {
  id: string;
  label: string;
  /** The component supports moving between documents. */
  detachable?: boolean;
  create(initial: VisibleView, host?: { onOpenPreview(): void }): ViewInstance;
}

/** A resident overlay, in one of two forms —
 * built-in plugins contribute a React component rendered in the host tree
 * (no props — it reads its own plugin-internal state and renders nothing
 * while idle); external plugins contribute a document path inside their own
 * bundle, kept mounted as a sandboxed full-window iframe under the plugin's
 * origin — hidden until the plugin calls `setOverlayVisible`. */
export type OverlayContribution =
  | {
      id: string;
      /** Built-in tier: mounted-but-empty until the plugin has something to
       * show. Visible by default. */
      Component: ComponentType;
    }
  | {
      id: string;
      /** External tier: a document path relative to the plugin's install
       * folder, shown full-window when the plugin asks. Hidden by default. */
      iframe: string;
    };

/** `title` on actions is tooltip semantics — it feeds the button's
 * `title`/`aria-label`, matching how the host's own bar icons work. It must
 * not be empty (registration refuses it) and a long one is trimmed: it is a
 * label, and the host has a strip to fit it in.
 *
 * PLACEMENT IS THE HOST'S. The bar has a ceiling, and past it a contribution
 * is reached from a menu rather than from a button of its own — no contract is
 * broken by that and none promises otherwise. What IS promised is that every
 * contribution stays reachable and `run` is one press away either way. A
 * plugin that needs a nearer press has three other visible surfaces: a dock
 * tab, an overlay, a command. */
export interface TopBarActionContribution {
  id: string;
  title: string;
  Icon?: ComponentType;
  run(): void;
}

export interface PaneActionContribution {
  id: string;
  title: string;
  Icon?: ComponentType;
  run(target: { workspace: WorkspaceRef; paneId: string }): void;
}

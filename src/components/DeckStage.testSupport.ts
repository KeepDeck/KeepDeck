import { act, createElement, type ComponentProps } from "react";
import { createRoot, type Root } from "react-dom/client";
import { vi } from "vitest";
import { present } from "@keepdeck/plugin-api/testing";
import type { RestartTarget } from "../ipc/generated/lifecycle/RestartTarget";
import type { Workspace, WorkspaceView } from "../domain/deck";
import { deckState, teamActsIn } from "../domain/deck/reducer.testSupport";
import {
  boardsShut,
  createAgentStatusTracker,
  createDeckStore,
  createStageGesture,
  createStageMeasure,
  createPaneUsage,
  sharedOf,
  shownFrame,
  type AgentStatusTracker,
  type StageGesture,
} from "../app/testing";
import { AppRuntimeProvider } from "../app/runtimeContext";
import { createDragManager, DragManagerProvider } from "../ui/dragManager";
import { askOf, type StageFrame } from "../presentation/stage/frameKey";
import { appCss, pageCss } from "../styles/testSupport";
import { DeckStage } from "./DeckStage";
import { createPaneInputFocusController } from "../presentation/paneInputFocusController";

export const liveRestart: RestartTarget = {
  instance: "instance-1", input: 1, run: 3,
  slot: { kind: "live", open: { op: 1, index: 0 }, session: 7 },
  conversation: { agent: "codex", session: "s-1" }, canResume: true,
};

/** Every intent the stage emits, each recording its calls — one set per
 * suite, cleared by the suite between its cases. */
export const deckStageCallbacks = () => ({
  onContinueSession: vi.fn(),
  onSelectPane: vi.fn(),
  onToggleFocus: vi.fn(),
  onMinimize: vi.fn(),
  onKeep: vi.fn(),
  onShowPane: vi.fn(),
  onCloseAgent: vi.fn(),
  onRenamePane: vi.fn(),
  onEnterTeam: vi.fn(),
  onOpenTeamBoard: vi.fn(),
  onOpenTask: vi.fn(),
  onAddTeam: vi.fn(),
  onOpenProjectSettings: vi.fn(),
  onAddTeamMember: vi.fn(),
  onChangeTeamDirectory: vi.fn(),
  onRenameTeam: vi.fn(),
  onDisbandTeam: vi.fn(),
  onResumeTeam: vi.fn(),
  onSuspendTeam: vi.fn(),
  onShapeTeam: vi.fn(),
  onRenameTeamStart: vi.fn(),
  onPaneTitle: vi.fn(),
  onStartFresh: vi.fn(),
  onStopAgent: vi.fn(),
  onResumeAgent: vi.fn(),
  onRetryProvision: vi.fn(),
  onRetryPlanBuild: vi.fn(),
  onAgentExited: vi.fn(),
  onAgentSpawnFailed: vi.fn(),
  onStartAgent: vi.fn(async () => ({ kind: "accepted" as const, op: 1, minted: { workspace: null, team: null, panes: [] } })),
  onRestartAgent: vi.fn(async () => ({
    kind: "accepted" as const,
    op: 1,
    minted: { workspace: null, team: null, panes: [] },
  })),
});

export type DeckStageCallbacks = ReturnType<typeof deckStageCallbacks>;

/** What a case says of the stage: its workspaces — with the view and the
 * spawn plans over them, which the stage cannot do without — and whatever
 * else it sets, a selection, a catalog. */
export interface DeckStageCase extends Record<string, unknown> {
  workspaces: Workspace[];
}

/** A suite's own props on top of its fixture: the case's view comes in per
 * workspace, before the suite opens its teams under it. */
export interface DeckStageOverrides extends Record<string, unknown> {
  viewByWs?: Record<string, Record<string, unknown>>;
  workspaces?: Workspace[];
}

/** One browser seam for the suite: the stage hands the same one down on
 * every render, as the app's controller does. */
const browser = sharedOf();

/** The frame of `ws`'s open team, in at once, as the frames are by the time
 * the stage shows: its tiles the members the view shows (shownFrame). */
const frameOf = (ws: Workspace, view: WorkspaceView | undefined): StageFrame | null => {
  const ask = askOf(ws, view);
  return ask === null ? null : { ask, frame: shownFrame(ask) };
};

/**
 * The stage's props for one case: ws-1 active, nothing selected, Codex in
 * the catalog and the catalog booted, nothing known of any pane yet, and
 * every open team's frame in. The case's own props win; the acts each team
 * offers follow its workspaces.
 */
export const deckStageProps = <Case extends DeckStageCase>(
  callbacks: DeckStageCallbacks,
  stageCase: Case,
) => ({
  journal: {},
  browserShared: browser,
  activeId: "ws-1",
  selectedPaneId: null,
  keyboardFocusEnabled: true,
  agents: [
    {
      id: "codex",
      label: "Codex",
      command: "codex",
      features: [],
      installed: true,
      path: null,
    },
  ],
  agentsReady: true,
  unavailableAgentReasons: new Map(),
  gitHeads: new Map(),
  markOf: () => "idle" as const,
  reachOf: () => null,
  idleBlocked: {},
  wakeFailed: {},
  paneActions: {
    "pane-1": { canWake: true, canStop: true, restart: liveRestart, suspendBlock: null },
    "pane-2": { canWake: true, canStop: true, restart: liveRestart, suspendBlock: null },
  },
  occupiedPanes: {},
  onForkOccupied: () => {},
  startupPanes: {},
  onForkStalled: () => {},
  onDismissOccupied: () => {},
  failedPanes: {},
  restartEpochs: {},
  frameOf,
  teamActsOf: teamActsIn(stageCase.workspaces),
  arrangement: null,
  ...callbacks,
  ...stageCase,
});

/** A divider's gesture that pins nothing: no stage was measured, so a
 * gesture begun asks no door and holds nothing. */
const quietGesture = createStageGesture({
  track: () => Promise.reject(new Error("no track is asked of a quiet gesture")),
  frame: () => Promise.reject(new Error("no frame is asked of a quiet gesture")),
  zones: () => Promise.reject(new Error("no zones are asked of a quiet gesture")),
  stage: { shape: () => Promise.reject(new Error("no shape is asked of a quiet gesture")) },
  measure: createStageMeasure(),
});

/** The page life's one drag manager, for the suite as for the app: the
 * stage hands the same one down on every render. */
const drags = createDragManager();

/** The stage under the runtime slice it reads — its panes' activity and
 * ctx%, a divider's gesture and where a pane is asked to take the keyboard
 * — and the page's drag manager; the panes' headers and the team cards read
 * the boards' feed: off, so no board, unless a case brings its own. */
export const stageElement = (
  props: ComponentProps<typeof DeckStage>,
  statusTracker: AgentStatusTracker = createAgentStatusTracker(),
  stageGesture: StageGesture = quietGesture,
  tasks: ReturnType<typeof boardsShut> = boardsShut(),
) =>
  createElement(
    AppRuntimeProvider,
    {
      runtime: {
        statusTracker,
        paneUsage: createPaneUsage(),
        tasks,
        stageGesture,
        deckStore: createDeckStore(deckState({ workspaces: props.workspaces, activeId: props.activeId, viewByWs: props.viewByWs })),
        paneInputFocus: createPaneInputFocusController(),
      },
    },
    createElement(DragManagerProvider, { manager: drags }, createElement(DeckStage, props)),
  );

/** The boxes App.tsx mounts DeckStage in, outermost first. App itself has
 * no rig — its controller needs the whole runtime — so they are written out
 * here, once, and DeckStage.testSupport.test.ts holds them to App.tsx. */
export const STAGE_SHELL = ["deck", "deck__main", "deck__body", "deck__stage"] as const;

/**
 * The stage where the app puts it: under the shipped sheets and index.html's
 * own first paint, in App's shell (STAGE_SHELL). Everything from the stage
 * down is the tree. `unmount` takes the root, the sheets and the shell away
 * again.
 */
export function mountStage(): { root: Root; unmount(): void } {
  const sheets = [appCss, pageCss].map((css) => {
    const sheet = document.createElement("style");
    sheet.textContent = css;
    document.head.append(sheet);
    return sheet;
  });
  const shell = STAGE_SHELL.map((box) => `<div class="${box}">`).join("") + "</div>".repeat(STAGE_SHELL.length);
  document.body.innerHTML = `<div id="root">${shell}</div>`;
  const root = createRoot(present(document.querySelector<HTMLElement>(`.${STAGE_SHELL[STAGE_SHELL.length - 1]}`), "the stage"));
  return {
    root,
    unmount() {
      act(() => root.unmount());
      for (const sheet of sheets) sheet.remove();
      document.body.innerHTML = "";
    },
  };
}

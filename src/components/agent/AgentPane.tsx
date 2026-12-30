import type { PointerEvent as ReactPointerEvent } from "react";
import { useRestart } from "./useRestart";
import type { StartFreshRoles } from "../../presentation/startFreshView";
import type { StartAfterExit } from "../../presentation/paneExitView";
import type { UnconnectedLaunch } from "../../domain/agents";
import type { IntentOutcome } from "../../domain/lifecycle";
import {
  idleReadsAsStopped,
  type AgentLifecycle,
  type PaneBody,
  type PaneIdle,
  type TeamProvisioning,
} from "../../domain/deck";
import {
  paneFrame,
  type PaneFramePlace,
} from "../../domain/status";
import { activityBadge } from "../../presentation/activityBadge";
import type { HoleForm } from "../../ipc/generated/terminal/HoleForm";
import type { MinimizeRefusal } from "../../presentation/stage/minimize";
import { startFailureText } from "../../presentation/lifecycleWords";
import { holeForm } from "../../presentation/stage/holeForm";
import type { TileStyle } from "../../presentation/stage/stageCss";
import { useWallClock } from "../../ui/useWallClock";
import { useRuntimePart } from "../../app/runtimeContext";
import { usePaneActivity } from "../../app/usePaneActivity";
import { usePaneRunsYolo } from "../../app/usePaneRunsYolo";
import { NOT_ASKED_YOLO, type PaneYoloStart } from "../../presentation/paneYolo";
import { usePaneContextPct } from "../../app/usePaneContextPct";
import { usePaneSessionState } from "../../app/usePaneSessionState";
import { AgentTerminal } from "./AgentTerminal";
import { AgentPaneHeader } from "./AgentPaneHeader";
import { keyboardMark, paneHeaderView } from "../../presentation/paneHeaderView";
import { paneExitView, type PaneExitAct } from "../../presentation/paneExitView";
import type { PaneTaskView } from "../../presentation/tasks/paneTaskView";
import { shownSession, STARTING_LABEL } from "../../presentation/terminal/paneTerminalView";
import { PaneExitStrip } from "./PaneExitStrip";
import { useFocusInside } from "./useFocusInside";
import type { AgentGlyphIcon } from "../../ui/AgentGlyph";
import { ProvisioningBody } from "./bodies/ProvisioningBody";
import { StoppedBody } from "./bodies/StoppedBody";
import { UnavailableBody } from "./bodies/UnavailableBody";
import type { UnavailableAgent } from "./unavailableAgent";

export type { UnavailableAgent } from "./unavailableAgent";

export interface AgentPaneProps {
  /** Pane id — used for drag-and-drop hit-testing ([F4], `data-pane-id`). */
  paneId: string;
  title: string;
  /** The agent's brand mark; absent/null draws the neutral fallback. */
  agentIcon?: AgentGlyphIcon | null;
  /** Catalog label for the mark's tooltip — the title can be renamed away
   * from the agent's name, the mark still says who runs here. */
  agentLabel?: string;
  /** The agent's own words for its failure codes, from the catalog. */
  failureLabels?: Readonly<Record<string, string>>;
  /** Where the agent stands — running, on its way up or down; null for a
   * pane the machine does not show. */
  reach: AgentLifecycle | null;
  /** Why the pane's agent runs without KeepDeck's setup, from its plan. */
  unconnected?: UnconnectedLaunch;
  /** The pane's working directory, which a path link in its terminal opens
   * relative to. */
  cwd?: string | null;
  /** How the pane was launched and asked to run — with the agent's own word
   * on its mode, what decides the header's standing YOLO chip, so the
   * disabled-prompts state is visible exactly while it holds. */
  yolo?: PaneYoloStart;
  /** The pane's place on a team, when it is on one — a settled fact handed
   * in, like every other badge here. Teams are formed through the deck's
   * commands (a lead assigns its members), so this is how the person
   * watching learns what the agents arranged among themselves. */
  team?: { id: string; name: string; role: string } | null;
  /** Whether the team badge must name the team too — true where the deck
   * runs more than one. Settled by the deck, which is the only level that
   * can see the other teams. */
  showTeamName?: boolean;
  /** The task its agent is on, as its header names it; null while none is
   * under way, or its board is not held. */
  task?: PaneTaskView | null;
  /** Open that task. */
  onOpenTask?(taskId: string): void;
  /** Whether this pane is currently on screen. */
  visible: boolean;
  /** Whether this pane is maximized to fill the grid. */
  focused: boolean;
  /** Whether this pane is hidden (display:none, still mounted) — because
   * another pane is maximized, or because it's minimized to the tray. */
  hidden: boolean;
  /** Whether this is the active pane — drives terminal keyboard focus.
   * The frame's selection rung does NOT read this: it comes from
   * [`framePlace`], which the stage states in layout terms. */
  selected: boolean;
  /** Whether global presentation surfaces allow terminal keyboard focus. */
  keyboardFocusEnabled: boolean;
  /** Whether the app's window has the OS's focus — the person is in it. */
  windowFocused: boolean;
  /** It stands alone on its grid (`aloneOnGrid`): its title has nothing
   * to tell apart. */
  alone: boolean;
  /** The only pane in its workspace: no maximize control ([U1]). Chrome
   * vocabulary only — a list row reads `solo: true` as well, so the frame
   * ladder must not learn "fills the stage" from it (that fact is
   * [`framePlace`]). */
  solo: boolean;
  /** The pane's place as the frame ladder sees it, stated by the stage —
   * the one surface that knows which layout renders (`solo` is chrome
   * vocabulary: true on every list row AND on a lone grid pane, but only
   * the grid pane fills the stage). This pane adds its live activity; the
   * domain ladder does all the ranking. */
  framePlace: PaneFramePlace;
  /** The pane has no process behind it, and why ([F7]) — render a quiet tile
   * instead of mounting a terminal (mounting is what spawns the PTY). */
  idle?: PaneIdle;
  /** Why the resume the user asked for could not be prepared; the pane stayed
   * stopped and the card says so. */
  wakeError?: string | null;
  /** The missing directory blocking revival, when the pane can't wake where it
   * was ([F7] restore reconcile). */
  blockedDir?: string | null;
  /** What Start fresh asks before the move: a role, when the pane's own
   * cannot come along to the workspace folder's team; null when it can. */
  startFreshRoles?: StartFreshRoles | null;
  /** Detach from the missing worktree and start fresh in the workspace cwd —
   * under `role` when the card asked for one. */
  onStartFresh?(role?: string): void;
  /** Ask for this pane back — the idle card's Resume and, on a pane whose
   * folder is gone, its "Look again". One gesture with two labels rather than
   * two props pointing at one handler: the card already knows which state it
   * is in, and the split invited a caller to wire only one of them. */
  onResume?(): void;
  /** The pane's worktree create in flight or failed — render a status card
   * instead of a terminal until it resolves (optimistic provisioning). */
  provisioning?: TeamProvisioning | null;
  /** The pane's agent can't run — render an explanatory card instead of a
   * terminal; mounting one would spawn the bare id as a command. The union
   * names WHY, because the recovery gestures differ: `no-plugin` means the
   * plugin is disabled or gone; `bin-missing` means it is enabled but the
   * agent's CLI is not installed. */
  unavailableAgent?: UnavailableAgent | null;
  /** The pane's spawn plan is still being built (async plugin hooks) —
   * render the quiet tile instead of a terminal; mounting would spawn
   * without the plan's identity args. */
  body: PaneBody;
  planError?: string;
  /** Retry building the pane's spawn plan (the error tile's "Try again"). */
  onRetryPlan?(): void;
  /** Re-issue the failed create from its stored intent. */
  onRetryProvision?(): void;
  /** Where the pane's tile lies on the grid — its sides read off the lines
   * of the stage's frame; null for a pane with no tile, which is hidden. */
  place: TileStyle | null;
  /** The pane's tile's hole as a form of the stage's area, as the frame
   * gives it; null for a pane with no tile. */
  form: HoleForm | null;
  /** Select the tile: a press in its body, the focus coming into it, or a
   * click on its header. */
  onSelect(): void;
  /** Its header pressed to grab the tile, to be moved. */
  onGrab(event: ReactPointerEvent): void;
  onToggleFocus(): void;
  /** Why this agent may not be minimized (`minimizeRefusal`) — null when it
   * may: its header's control shows, and its menu's line is greyed with
   * why, by it. */
  minimize: MinimizeRefusal | null;
  /** Minimize this agent out of the grid. The session keeps running — the
   * pane stays mounted, hidden, until it is shown again. */
  onStop?(): void;
  onRestartRunning?(): void;
  onMinimize(): void;
  /** On loan to the maximize the stage shows (`onShownLoan`): shown into
   * it with its reason kept — its header offers Keep on the stage. */
  keep: boolean;
  /** Keep this agent on the stage once the maximize ends. */
  onKeep(): void;
  onClose(): void;
  /** Set a manual name ([F11]); an empty name reverts to auto/derived. */
  onRename(name: string): void;
  /** Terminal title changed (OSC) — feeds auto-naming ([F11]). */
  onTitle(title: string): void;
  /** The PTY process ended — the resume-failure detector listens upstream. */
  onExited?(code: number | null): void;
  /** The spawn itself failed — feeds the notification center upstream. */
  onSpawnFailed?(message: string): void;
  /** The agent session this pane would come back to, or null when it would
   * start a new one. The id itself rather than a "can resume" flag: the idle
   * card names the session it will resume, and a flag beside the id would be
   * a second source for the same fact. */
  resumeSessionId?: string | null;
  /** The pane's refused resume holds a LIVE outside session: the binding
   * stayed, and this note is the card's offer — fork a copy, or leave it.
   * Distinct from `idle`/`stopped`: the conversation is alive, just not
   * ours to resume. */
  occupied?: { registry: "live" | "unknown"; name: string | null } | null;
  /** Fork the live session into a copy on this pane's team (the occupied
   * card's primary: a copy keeps reporting to the deck). */
  onForkOccupied?(): void;
  /** Stop offering the choice; the pane stays visible and bound. */
  onDismissOccupied?(): void;
  /** This pane's continuation is still waiting to paint: when the wait began,
   * and whether it has already outlasted a healthy start. Passed straight
   * through to the terminal's launch overlay — the pane makes no decision
   * about it. */
  startup?: { since: number; slow: boolean } | null;
  /** Fork the session this pane is bound to onto its team, nothing killed —
   * the way out offered beside a start that has gone quiet. */
  onForkStalled?(): void;
  /** Manually restart an exited agent, either from its binding or fresh. */
  /** Answers what it did. NOT optional-returning: a caller that resolved with
   * nothing would leave the card promising a restart that stood down, which is
   * the bug the outcome exists to prevent. */
  onRestart?(mode: StartAfterExit): Promise<IntentOutcome>;
  canStart?: boolean;
  canStartFresh?: boolean;
}

/**
 * One agent tile in the grid: a thin header (title + maximize + close) over a
 * live terminal pane. Status/telemetry on the header come with the
 * observability milestone.
 */
export function AgentPane({
  paneId,
  title,
  agentIcon,
  agentLabel,
  failureLabels,
  reach,
  unconnected,
  cwd,
  yolo,
  team,
  showTeamName,
  task = null,
  onOpenTask,
  visible,
  focused,
  hidden,
  selected,
  keyboardFocusEnabled,
  windowFocused,
  alone,
  solo,
  framePlace,
  idle,
  wakeError,
  blockedDir,
  provisioning,
  unavailableAgent,
  body,
  planError,
  onRetryPlan,
  place,
  form,
  onSelect,
  onGrab,
  onToggleFocus,
  minimize,
  onStop,
  onRestartRunning,
  onMinimize,
  keep,
  onKeep,
  onClose,
  onRename,
  onTitle,
  onExited,
  onSpawnFailed,
  resumeSessionId,
  occupied,
  onForkOccupied,
  onDismissOccupied,
  startup,
  onForkStalled,
  canStart = true,
  canStartFresh = false,
  onRestart,
  onStartFresh,
  startFreshRoles,
  onResume,
  onRetryProvision,
}: AgentPaneProps) {
  // The live context-occupancy meter for this pane's header — moved off the
  // usage popover, where the per-session rows crowded together and were hard
  // to track. A narrow selector: only this pane re-renders when its own ctx%
  // changes.
  const ctxPct = usePaneContextPct(paneId);
  // What the agent is doing right now (working / waiting / done / failed) —
  // a settled fact from the status tracker; the view only renders it.
  const activity = usePaneActivity(paneId);
  // Whether the header wears the YOLO chip — the agent's own word on its
  // mode once it said one, else its launch, settled by the presentation.
  const runsYolo = usePaneRunsYolo(paneId, yolo ?? NOT_ASKED_YOLO);
  // Asked, not re-derived: the deck asks the same question about the same
  // pane for the tray's marker, and the two must not be able to disagree. A
  // wake that failed and was not put back down stays down too.
  const stopped = idleReadsAsStopped(idle, !!blockedDir || !!wakeError);
  // The PTY process has exited (terminal end-state); shows the [U4] placeholder.
  // Read from the session registry rather than remembered here: a pane that
  // exited, was suspended and then resumed kept a local copy alive and painted
  // this card, with a working Restart button, over its fresh terminal.
  const session = usePaneSessionState(paneId);
  // Both terminal states, not just the clean one. A spawn that FAILED leaves
  // no process either, and the sweep will not re-acquire while the registry
  // holds any state for the pane — so with only `exited` handled, a pane whose
  // program could not be launched at all had no strip, no Restart and no way
  // back short of closing it.
  const needsChoice = body === "waiting" && reach?.kind === "failed-to-start";
  const ended = session.kind === "exited" || session.kind === "failed" ? session : null;
  // A successful restart remounts the whole pane via its epoch. Until then
  // both choices stay inert, and a pane that stops resets the machine —
  // see [`useRestart`], where those two rules live with their reasoning.
  const { restarting, restartFailed, refusal: restartRefusal, restart } = useRestart(onRestart, idle, !canStart && canStartFresh);
  // The strip under the terminal once its program has ended — whether there
  // is one, what it says and what it offers are the view's.
  const exit = paneExitView({
    ended,
    occupied: occupied ?? null,
    idle: !!idle,
    unavailable: !!unavailableAgent,
    needsChoice,
    canStart,
    canStartFresh,
    restart: onRestart ? { restarting, failed: restartFailed, refusal: restartRefusal } : null,
    canLeave: !!onDismissOccupied,
  });
  // What its terminal is counted in cells by: its tile's form, or its
  // hole's box while the strip stands under it.
  const terminalForm = holeForm(form, exit);
  const actOnExit = (act: PaneExitAct) => {
    switch (act.kind) {
      case "restart":
        return restart(act.mode);
      case "fork":
        return onForkOccupied?.();
      case "leave":
        return onDismissOccupied?.();
    }
  };
  // The suspended card and the activity tooltip both date themselves, so the
  // clock has to move even when nothing else re-renders this pane: a quiet
  // deck would otherwise read "now" for as long as it stayed quiet. Either
  // presence arms it; nothing dated leaves it still, which matters because a
  // deck runs one of these per pane.
  const now = useWallClock(0, idle?.reason === "suspended" || activity !== undefined);
  // The context meter belongs on a LIVE pane only — a frozen, undimmed ctx% on
  // an exited / idle / unavailable / provisioning pane would read as live
  // (its last usage report lingers in the store until the pane leaves the deck).
  // The domain's answer, not a second derivation of it: a frozen ctx% on an
  // exited / idle / unavailable / provisioning pane would read as live.
  const paneLive = !ended && body === "terminal";
  // Activity renders VERBATIM from the tracker — no liveness re-derivation
  // here. "Activity describes a live process" has one home: the status
  // channel gates ingest on a live process and clears a pane the moment
  // its process dies, so whatever the store holds is current by contract.
  const activityView = activity ? activityBadge(activity, failureLabels) : null;
  // The ONE frame this pane wears — the domain ladder ranks attention, the
  // full-bleed gate, selection and the activity tail. This view contributes
  // only facts: its live activity, and the place the stage stated.
  const frame = paneFrame({ activity, ...framePlace });
  // The session whose terminal the pane shows, if any.
  const shown = shownSession(session);
  // Whether the page's focus is in this tile — watched, never moved.
  const focus = useFocusInside();
  const paneInputFocus = useRuntimePart("paneInputFocus");
  // Where the keys go, as the title says it — from the facts their holders
  // keep: the hole's input is there once the terminal body shows a session
  // (the hole mounts it with the session's terminal), as its keyboard reads
  // it.
  const mark = keyboardMark({
    input: body === "terminal" && shown !== null,
    visible,
    selected,
    keyboardFocusEnabled,
    windowFocused,
    focusInside: focus.inside,
    alone,
  });
  return (
    <section
      data-pane-id={paneId}
      tabIndex={-1}
      // A stopped pane is dimmed so a grid of six reads at a glance: which
      // ones are actually running is otherwise only visible by looking into
      // each body.
      className={`pane${hidden ? " pane--hidden" : ""}${frame === "none" ? "" : ` pane--frame-${frame}`}${stopped ? " pane--idle" : ""}`}
      style={place ?? undefined}
      onFocus={(event) => {
        onSelect();
        focus.onFocus(event);
      }}
      onBlur={focus.onBlur}
    >
      <AgentPaneHeader
        paneId={paneId}
        title={title}
        agentIcon={agentIcon}
        agentLabel={agentLabel}
        focused={focused}
        solo={solo}
        view={paneHeaderView({
          activity: activityView,
          reach,
          unconnected,
          now,
          ctxPct,
          paneLive,
          team,
          showTeamName,
        })}
        keyboardFocusEnabled={keyboardFocusEnabled}
        mark={mark}
        yolo={runsYolo}
        task={task}
        onOpenTask={(taskId) => onOpenTask?.(taskId)}
        onGiveBack={() => paneInputFocus.requestFocus(paneId)}
        minimize={minimize}
        keep={keep}
        onRename={onRename}
        onStop={onStop}
        onRestartRunning={onRestartRunning}
        onMinimize={onMinimize}
        onKeep={onKeep}
        onToggleFocus={onToggleFocus}
        onClose={onClose}
        onSelect={onSelect}
        onGrab={onGrab}
      />
      {/* A press in the body selects the tile; one on its header does not
          (its header selects it by a click). */}
      <div className="pane__body" onMouseDown={onSelect}>
        {body === "provisioning" && provisioning ? (
          <ProvisioningBody
            provisioning={provisioning}
            {...(onRetryProvision ? { onRetry: onRetryProvision } : {})}
          />
        ) : body === "agent-unavailable" && unavailableAgent ? (
          <UnavailableBody agent={unavailableAgent} />
        ) : body === "stopped" && idle ? (
          <StoppedBody
            idle={idle}
            stopped={stopped}
            blockedDir={blockedDir}
            wakeError={wakeError}
            resumeSessionId={resumeSessionId}
            now={now}
            {...(onResume ? { onResume } : {})}
            startFreshRoles={startFreshRoles ?? null}
            {...(onStartFresh ? { onStartFresh } : {})}
          />
        ) : body === "plan-failed" ? (
          // The spawn plan FAILED to build (e.g. a remote spawn.plan threw).
          // The pane would otherwise hang on "Starting…" forever — surface
          // the failure and offer a retry (drops it + re-runs the build).
          <div className="pane__card" role="status">
            <span className="pane__exit-title">Couldn't start this agent</span>
            <span className="pane__exit-sub">
              {planError !== undefined ? startFailureText(planError) : "Its spawn plan failed to build — see the log for details."}
            </span>
            {onRetryPlan && (
              <button
                type="button"
                className="pane__card-action"
                onClick={onRetryPlan}
              >
                Try again
              </button>
            )}
          </div>
        ) : body === "waiting" ? (
          // The spawn plan is a beat away (async plugin hooks) — same quiet
          // tile as a waking pane; it resolves within milliseconds.
          <div className="pane__card" role="status">
            <span className="pane__exit-title">{needsChoice ? "Waiting for your choice" : STARTING_LABEL}</span>
          </div>
        ) : body === "terminal" ? (
          <AgentTerminal
            paneId={paneId}
            session={shown}
            cwd={cwd}
            form={terminalForm}
            visible={visible}
            selected={selected === true}
            keyboardFocusEnabled={keyboardFocusEnabled ?? true}
            onExit={(code, replayed) => {
              // A replay is attachPane re-announcing an old death to a
              // remounted view (plugin toggled off/on over a crashed pane) —
              // the card must return, but upstream once-per-death reactions
              // (crash notification, resume recovery) must not re-fire.
              if (!replayed) onExited?.(code);
            }}
            onSpawnError={(message, replayed) => {
              // Replays restore the strip for a remounted view; the
              // once-per-failure notification hears only the live event.
              if (!replayed) onSpawnFailed?.(message);
            }}
            onTitle={onTitle}
            {...(startup ? { startupSince: startup.since, startupSlow: startup.slow } : {})}
            {...(onForkStalled ? { onForkStalled } : {})}
          />
        ) : body === "provisioning" ||
          body === "agent-unavailable" ||
          body === "stopped" ? (
          // Those three rungs also need the prop that carries their detail,
          // and it is the deck that pairs the two. A body without its detail
          // describes nothing, so render nothing — never the terminal the old
          // fall-through reached for.
          null
        ) : (
          // Every member of the union is answered above, so a NEW one is a
          // type error HERE. That is the whole point of the body being a
          // closed set, and it is what the old hand-written ladder could not
          // give: an unhandled state fell through to a terminal, mounted for a
          // pane that must not have one.
          unreachableBody(body)
        )}
        {exit && <PaneExitStrip view={exit} onAct={actOnExit} />}
      </div>
    </section>
  );
}

/**
 * The body ladder answers every [`PaneBody`] there is, so this is dead at
 * runtime — it exists to make a NEW member a type error here rather than a
 * silent fall-through. It renders nothing if a mismatched prop pair ever
 * reaches it: a blank body is the honest answer to a state nobody described,
 * and strictly better than the terminal the old ladder would have mounted for
 * a pane that must not have one.
 */
function unreachableBody(body: never): null {
  void body;
  return null;
}


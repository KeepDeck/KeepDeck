/**
 * The stage's writer: the actions of the view that move a frame's key — a
 * team entered or left, a pane minimized, maximized, woken, shown to the
 * person or revealed for an agent — written through the deck's one queue of
 * writes (deckWrites), each only once the frame of the deck it makes is in.
 * The deck's other writer is the owner of the lifecycle's commands
 * (lifecycle/deckCommands): between the two, every write that moves a
 * frame's key.
 *
 * Each action is one write of the queue. One the frames' fault kept back
 * wrote nothing: the view stays as it was, and the action answers failed,
 * the fault's code logged and said in the hint channel. One the runtime
 * outlived wrote nothing either, and answers gone, saying nothing. A
 * minimize refused — the last on its grid (`minimizeOn`) — writes nothing:
 * it answers refused at once, and the refusal is said in the hint channel.
 * Every spotlight the stage moves is flipped by one step (`flipSpotlightOn`),
 * so a member on loan to a maximize that ends goes back to the shelf with
 * the selection repaired, whichever action ended it.
 *
 * An item of a team's shape — the ⋯'s Even grid, lead + others, Undo, a
 * divider's release or double-click — is the arrangement's to decide: asked
 * of its machine first, and only an outcome it did not refuse writes the
 * view after it (`afterShapeOn`): a side a divider's release took past its
 * minimum is minimized only by that outcome, each member by the one way a
 * minimize goes (`minimizeOn`), in the same write. That write renews the
 * team at the state the outcome was answered in, so the frame of the new
 * shape is in before the view is written — and before the action is
 * answered even when the view stays as it was. Once it ended, the
 * hint its end shows (`hintOfShape`) — the plaque with its Undo, the
 * machine's refusal, no answer — goes up in the hint channel, after the
 * write; a divider's resize shows none, and takes its team's plaque down.
 * The plaque's Undo takes the plaque down at once, and is such an item of
 * its team's.
 */
import type { arrangementAsk, AskAnswer, FrameFault } from "../ipc/arrangement";
import type { Intent } from "../ipc/generated/arrangement/Intent";
import { log } from "../ipc/log";
import { hintOfShape, PLAQUE_UNDO, type Hint, type Plaque } from "../presentation/hints";
import { inFrontOn, revealOn, showOn, type PaneSelectionPort, type RevealSteps } from "../presentation/paneViewActions";
import { afterShapeOn, openFromCardOn, type ShapeAsk, type ShapeResult } from "../presentation/stage/afterShape";
import { minimizeOn, type MinimizeRefusal, type MinimizeSteps } from "../presentation/stage/minimize";
import { flipSpotlightOn, keepOn } from "../presentation/stage/unhide";
import type { DeckDraft, DeckWrites } from "./deckWrites";
import type { HintChannel } from "./hintChannel";
import { stageReply } from "./stageReply";
import { logFrameFault, type Renew } from "./stageFrames";

/** How an action of the stage ended: written, or kept back by the frames'
 * fault, or outlived by the runtime — nothing written. */
export type StageOutcome = { kind: "done" } | { kind: "failed"; fault: FrameFault } | { kind: "gone" };

/** How a minimize ended: as any action of the stage, or refused — nothing
 * written. */
export type MinimizeOutcome = StageOutcome | { kind: "refused"; refusal: MinimizeRefusal };

export interface StageActions {
  /** Open `team` on the workspace's stage. */
  enterTeam(workspaceId: string, team: string): Promise<StageOutcome>;
  /** Open `team` from its card (`openFromCardOn`): as `enterTeam`, unless
   * a rename started on the workspace's cards before it is written. */
  enterFromCard(workspaceId: string, team: string): Promise<StageOutcome>;
  /** Back from the open team to the workspace's team cards. */
  leaveTeam(workspaceId: string): Promise<StageOutcome>;
  /** Minimize a pane (`minimizeOn`) as one write; refused while it is the
   * last on its grid — nothing written, the refusal said in the hint
   * channel. A pane comes back by a show. */
  minimize(workspaceId: string, paneId: string): Promise<MinimizeOutcome>;
  /** Maximize a pane on its team's grid, or bring the grid back
   * (`flipSpotlightOn`) — a member on loan to the maximize back on the
   * shelf, the selection off it. */
  flipMaximized(workspaceId: string, paneId: string): Promise<StageOutcome>;
  /** Keep a member on loan to its grid's maximize on the stage (`keepOn`):
   * the reasons it was hidden by taken off, the maximize left as it is —
   * as one write. */
  keep(workspaceId: string, paneId: string): Promise<StageOutcome>;
  /** Show a pane to the person (`inFrontOn` with `showOn`) — its workspace
   * on screen, its team open, in the maximize when one is up on its grid
   * (on loan to it, its reasons kept), else every reason it is hidden off,
   * and selected — as one write. */
  show(workspaceId: string, paneId: string): Promise<StageOutcome>;
  /** Bring a pane into view for an agent's ask (`inFrontOn` with
   * `revealOn`) — its workspace on screen, its team open, every reason it is
   * hidden off, the spotlight on it when one is up, and selected — as one
   * write. */
  reveal(workspaceId: string, paneId: string): Promise<StageOutcome>;
  /** Ask `team`'s arrangement what an item of its shape asks — its intent,
   * from where it was chosen — and write the view after the outcome, once
   * the frame of the shape it made is in; then show the hint its end
   * shows. */
  shape(workspaceId: string, team: string, ask: ShapeAsk): Promise<ShapeResult>;
  /** The plaque's Undo: the plaque down at once, then its team's change
   * taken back as an item of its shape asks it (`PLAQUE_UNDO`). */
  undoPlaque(plaque: Plaque): Promise<ShapeResult>;
  /** A rename started on a team card of the workspace: a team an item of a
   * card's shape asked before it is not opened over the field
   * (`afterShapeOn`). */
  renameStarted(workspaceId: string): void;
}

/** The steps a show, a reveal, a landing and a minimize take, each its
 * transition on `draft` — the one adapter, for both of the deck's writers. */
export function stageSteps(draft: DeckDraft): RevealSteps & PaneSelectionPort & MinimizeSteps {
  return {
    getSnapshot: draft.getSnapshot,
    open: draft.openTeam,
    unminimize: draft.toggleMinimize,
    unsuspend: draft.restoreSuspendedPane,
    spotlight: draft.toggleFocus,
    selectWorkspace: draft.selectWorkspace,
    selectPane: draft.selectPane,
    minimize: draft.toggleMinimize,
  };
}

interface PendingVisibility {
  workspaceId: string;
  fact: Extract<Intent, { kind: "visibilityWritten" }>;
  hint?: Hint;
  sending?: Promise<ShapeResult>;
}

interface ShapeTurn {
  successor: AbortSignal;
  canApplyFocus?: () => boolean;
  release(): void;
}

const CONFIRM_RETRY_MS = 1_000;

const DONE: StageOutcome = { kind: "done" };
const WAIT_FOR_SHAPE = Symbol("wait for a successor shape");

/** How a write of the stage ended: done — with what its plan answered — or
 * not written, as an action's outcome says. */
type Wrote<T> = { kind: "done"; value: T } | Exclude<StageOutcome, { kind: "done" }>;

export function createStageActions(
  writes: DeckWrites,
  hints: Pick<HintChannel, "show" | "dismiss" | "shaped" | "current">,
  /** The arrangement's door a team's shape is asked through. */
  arrangement: { ask: typeof arrangementAsk },
): StageActions & { dispose(): void } {
  let disposed = false;
  // A second shape ask must see the first one's committed step on this team.
  const shaping = new Map<string, { result: Promise<ShapeResult>; successor: AbortController }>();
  // Only an explicit refusal leaves the earlier Focus current.
  const delayedFocus = new Map<string, AbortSignal>();
  // If the IPC answer is lost after the write, replay its fact before the next ask.
  const unconfirmed = new Map<string, PendingVisibility>();
  /** The renames started on each workspace's team cards, counted. */
  const renames = new Map<string, number>();
  const renamesOn = (workspaceId: string) => renames.get(workspaceId) ?? 0;
  /** Whether a rename started on the workspace's cards since now: what an
   * open asked from its cards reads as it is planned, and — as its write's
   * basis — again once its frames are in, so one started while they were
   * on the way has it planned anew. */
  const renamedSince = (workspaceId: string) => {
    const asked = renamesOn(workspaceId);
    return () => renamesOn(workspaceId) !== asked;
  };

  function focusViewAt(workspaceId: string, team: string, owner: AbortSignal, renamed?: () => boolean) {
    const from = writes.location();
    const spotlights = writes.viewOf(workspaceId)?.focus;
    return () => {
      const here = writes.location();
      const focus = writes.viewOf(workspaceId)?.focus;
      // Preserve a newer maximize and its keyboard owner. Only the original
      // visit to the cards may still open the team on the person's behalf.
      return delayedFocus.get(team) === owner && !shaping.has(team) && (!focus || focus === spotlights) && here.workspaceId === workspaceId &&
        (here.team === team || (here === from && here.team === undefined && !renamed?.()));
    };
  }

  /** One write of the queue, planned by `plan` on its draft — with
   * `renew`, once the frames of the renewed team are of its state, and
   * `basis`, what the plan reads besides — and, once written, what the plan
   * answered; the frames' fault logged. */
  async function wrote<T>(plan: (draft: DeckDraft) => T, renew?: Renew, basis?: () => boolean): Promise<Wrote<T>> {
    const done = await writes.write(plan, renew, basis);
    if (done.kind === "written") return { kind: "done", value: done.value };
    if (done.kind === "gone") return done;
    logFrameFault("the stage wrote nothing", done.fault);
    return { kind: "failed", fault: done.fault };
  }

  /** One write of the queue (`wrote`), the frames' fault said in the hint
   * channel. */
  async function written<T>(plan: (draft: DeckDraft) => T, basis?: () => boolean): Promise<Wrote<T>> {
    const outcome = await wrote(plan, undefined, basis);
    if (outcome.kind === "failed") hints.show({ kind: "stageFailed", fault: outcome.fault });
    return outcome;
  }

  /** An action of one write (`written`) whose plan answers nothing. */
  async function act(plan: (draft: DeckDraft) => void, basis?: () => boolean): Promise<StageOutcome> {
    const outcome = await written(plan, basis);
    return outcome.kind === "done" ? DONE : outcome;
  }

  /** `paneId` minimized as one write (`minimizeOn`); refused — nothing
   * written, so answered at once — the refusal said in the hint channel. */
  async function minimize(workspaceId: string, paneId: string): Promise<MinimizeOutcome> {
    const outcome = await written((draft) => minimizeOn(stageSteps(draft), workspaceId, paneId));
    if (outcome.kind !== "done") return outcome;
    const refusal = outcome.value;
    if (refusal === null) return DONE;
    hints.show({ kind: "minimizeRefused", refusal });
    return { kind: "refused", refusal };
  }

  async function shapeReply(team: string, intent: Intent, request: Promise<AskAnswer>, turn: ShapeTurn): Promise<AskAnswer | null> {
    // A gesture only proposes visibility. Dropping its reply leaves deck and Undo intact.
    const answer = await stageReply(request, intent.kind === "gestureMinimized" ? undefined : turn.successor);
    if (answer?.kind === "answered" && answer.answered.outcome.kind === "refused") return answer;
    delayedFocus.delete(team);
    if (disposed || answer !== null || intent.kind !== "leadOthers") return answer;

    // Release the caller and the team's queue. The original Focus can still
    // finish its view once every successor has answered without replacing it.
    delayedFocus.set(team, turn.successor);
    turn.release();
    const late = await request;
    return await waitForFocusTurn(team, turn.successor) ? late : null;
  }

  async function waitForFocusTurn(team: string, owner: AbortSignal): Promise<boolean> {
    while (delayedFocus.get(team) === owner) {
      const next = shaping.get(team);
      if (!next) return true;
      await next.result;
    }
    return false;
  }

  async function ask(team: string, intent: Intent, turn?: ShapeTurn): Promise<Extract<AskAnswer, { kind: "answered" }> | { kind: "gone" } | { kind: "unanswered" }> {
    if (disposed) return { kind: "gone" };
    const request = arrangement.ask(team, intent);
    const answer = await (turn ? shapeReply(team, intent, request, turn) : stageReply(request));
    if (disposed) return { kind: "gone" };
    if (answer === null) return { kind: "unanswered" };
    if (answer.kind === "answered") return answer;
    log.warn("web:stage", `the layout's ask got no answer: ${intent.kind} of ${team}: ${answer.fault.error}`);
    return { kind: "unanswered" };
  }

  async function sendFact(team: string, pending: PendingVisibility): Promise<ShapeResult> {
    const reply = await ask(team, pending.fact);
    if (reply.kind === "gone") return reply;
    if (reply.kind === "unanswered" || reply.answered.outcome.kind === "visibility") return { kind: "confirming" };
    const { outcome } = reply.answered;
    const result: ShapeResult = outcome.kind === "refused" ? { kind: "refused", refusal: outcome.refusal } : { kind: "done", outcome };
    unconfirmed.delete(team);
    if (pending.hint && hints.current() === pending.hint) {
      hints.dismiss(pending.hint);
      const end = hintOfShape(pending.workspaceId, team, result, writes.viewOf(pending.workspaceId));
      if (end) hints.shaped(end);
    }
    return result;
  }

  // A retry and an Undo arriving together must see the same acknowledgement.
  function confirm(team: string, pending: PendingVisibility): Promise<ShapeResult> {
    pending.sending ??= sendFact(team, pending).finally(() => {
      delete pending.sending;
    });
    return pending.sending;
  }

  function retryConfirmation(team: string, pending: PendingVisibility): void {
    setTimeout(async () => {
      if (unconfirmed.get(team) !== pending) return;
      if ((await confirm(team, pending)).kind === "confirming") retryConfirmation(team, pending);
    }, CONFIRM_RETRY_MS);
  }

  /** `team`'s arrangement asked `intent`, and the view after its outcome
   * written as one write — with the team renewed at the state the outcome
   * was answered in. */
  async function shaped(workspaceId: string, team: string, { intent, asker, moveSelectionIsCurrent }: ShapeAsk, turn: ShapeTurn, renamed?: () => boolean): Promise<ShapeResult> {
    if (disposed) return { kind: "gone" };
    const previous = unconfirmed.get(team);
    if (previous) {
      const confirmed = await confirm(team, previous);
      // Undo consumes the current step, and a new gesture replaces the
      // attempt. Neither can proceed safely until the host took this fact.
      if (confirmed.kind === "confirming" && (intent.kind === "undo" || intent.kind === "gestureMinimized")) return confirmed;
    }
    const answer = await ask(team, intent, turn);
    if (answer.kind !== "answered") return answer;
    const { rev, outcome } = answer.answered;
    if (outcome.kind === "refused") return { kind: "refused", refusal: outcome.refusal };
    const { canApplyFocus } = turn;
    const plan = (draft: DeckDraft) => {
      if (canApplyFocus && !canApplyFocus()) {
        // A successor may already have changed the host. Leave the queue
        // before waiting for its answer, since its own write uses this queue.
        if (shaping.has(team)) throw WAIT_FOR_SHAPE;
        return [];
      }
      return afterShapeOn(
        stageSteps(draft), workspaceId, team, outcome, asker,
        renamed?.() ?? false, moveSelectionIsCurrent?.() ?? true, intent,
      );
    };
    let view: Wrote<string[]>;
    for (;;) {
      try {
        view = await wrote(plan, { team, rev }, canApplyFocus ?? moveSelectionIsCurrent ?? renamed);
        break;
      } catch (error) {
        if (error !== WAIT_FOR_SHAPE) throw error;
        if (!(await waitForFocusTurn(team, turn.successor))) return { kind: "unanswered" };
      }
    }
    switch (view.kind) {
      case "done": {
        if (outcome.kind !== "visibility") return { kind: "done", outcome };
        if (disposed) return { kind: "gone" };
        const fact = { kind: "visibilityWritten", attempt: outcome.attempt, panes: view.value } as const;
        const pending = { workspaceId, fact };
        unconfirmed.set(team, pending);
        const result = await confirm(team, pending);
        if (result.kind === "confirming") retryConfirmation(team, pending);
        return result;
      }
      case "failed":
        return { kind: "failed", fault: view.fault, outcome };
      case "gone":
        return view;
    }
  }

  /** `team`'s shape asked `ask`, the view written after it, and the hint
   * its end shows shown — or the plaque it takes down taken down. */
  async function shape(workspaceId: string, team: string, ask: ShapeAsk): Promise<ShapeResult> {
    const renamed = ask.asker === "card" ? renamedSince(workspaceId) : undefined;
    const successor = new AbortController();
    const canApplyFocus = ask.intent.kind === "leadOthers" ? focusViewAt(workspaceId, team, successor.signal, renamed) : undefined;
    const run = () => new Promise<ShapeResult>((resolve, reject) => {
      const turn: ShapeTurn = {
        successor: successor.signal,
        release() {
          turn.canApplyFocus = canApplyFocus;
          resolve({ kind: "unanswered" });
        },
      };
      shaped(workspaceId, team, ask, turn, renamed).finally(() => {
        if (delayedFocus.get(team) === turn.successor) delayedFocus.delete(team);
      }).then(resolve, reject);
    });
    const previous = shaping.get(team);
    previous?.successor.abort();
    const current = previous ? previous.result.then(run, run) : run();
    shaping.set(team, { result: current, successor });
    let result: ShapeResult;
    try {
      result = await current;
    } finally {
      if (shaping.get(team)?.result === current) shaping.delete(team);
    }
    if (disposed) return { kind: "gone" };
    const end = hintOfShape(workspaceId, team, result, writes.viewOf(workspaceId));
    if (end !== null) {
      const pending = unconfirmed.get(team);
      if (result.kind === "confirming" && pending && end.kind === "show") pending.hint = end.hint;
      hints.shaped(end);
    }
    return result;
  }

  return {
    dispose() {
      disposed = true;
      for (const { successor } of shaping.values()) successor.abort();
      unconfirmed.clear();
      delayedFocus.clear();
    },
    enterTeam: (workspaceId, team) => act((draft) => draft.openTeam(workspaceId, team)),
    enterFromCard(workspaceId, team) {
      const renamed = renamedSince(workspaceId);
      return act((draft) => openFromCardOn(stageSteps(draft), workspaceId, team, renamed()), renamed);
    },
    leaveTeam: (workspaceId) => act((draft) => draft.closeTeam(workspaceId)),
    minimize,
    flipMaximized: (workspaceId, paneId) => act((draft) => flipSpotlightOn(stageSteps(draft), workspaceId, paneId)),
    keep: (workspaceId, paneId) => act((draft) => keepOn(stageSteps(draft), workspaceId, paneId)),
    show: (workspaceId, paneId) => act((draft) => inFrontOn(stageSteps(draft), workspaceId, paneId, showOn)),
    reveal: (workspaceId, paneId) => act((draft) => inFrontOn(stageSteps(draft), workspaceId, paneId, revealOn)),
    shape,
    undoPlaque(plaque) {
      hints.dismiss(plaque);
      return shape(plaque.workspaceId, plaque.team, PLAQUE_UNDO);
    },
    renameStarted(workspaceId) {
      renames.set(workspaceId, renamesOn(workspaceId) + 1);
    },
  };
}

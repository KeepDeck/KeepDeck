import { needsPerson } from "../domain/status";
import type { UnconnectedLaunch } from "../domain/agents";
import { isAgentDown, type AgentLifecycle } from "../domain/deck";
import type { ActivityBadge, ActivityTone } from "./activityBadge";
import { AGENT_DOWN_WORDS } from "./agentDownWords";
import { agentMark } from "./agentMark";
import { unconnectedLaunchView } from "./unconnectedLaunchView";
import { contextLevel, type UsageLevel } from "./usage/format";
import { formatAge } from "./format";
import { teamBadgeTitle } from "@keepdeck/ui-kit/teamWords";
import { minimizeRefusalText } from "./arrangementWords";
import type { MinimizeRefusal } from "./stage/minimize";
import { holdsKeyboard, type PaneKeyboardState } from "./terminal/paneTerminalView";

/** What a pane's header shows, settled — the header maps it and decides
 * nothing. */
export interface PaneHeaderView {
  /** The status dot. A pane whose agent the deck cannot hear — run without
   * KeepDeck's setup, or given no bridge — wears `unconnected`: it can report
   * nothing, so the dot says why instead. */
  status: { tone: ActivityTone | "starting" | "stopped" | "unconnected"; label: string; tooltip: string };
  /** The state in words, beside the controls — only while the agent needs
   * a person (waiting) or has stopped short (failed). Working and done are
   * the dot's to say; words for them would be the header talking all day. */
  stateWord: string | null;
  /** Which teammate this is: the role, the address teammates write to —
   * and the team too where the deck runs more than one. */
  role: { text: string; title: string } | null;
  /** How full the agent's context is, while it has a live process. */
  ctx: { label: string; title: string; level: UsageLevel } | null;
}

export interface PaneHeaderInput {
  activity: ActivityBadge | null;
  /** Where the agent stands; null for a pane the machine does not show. */
  reach: AgentLifecycle | null;
  /** Why the deck cannot hear the pane's agent, when it cannot; absent for
   * a connected one. */
  unconnected?: UnconnectedLaunch;
  /** The minute clock the tooltip ages against. */
  now: number;
  ctxPct: number | undefined;
  paneLive: boolean;
  team: { name: string; role: string } | null | undefined;
  showTeamName: boolean | undefined;
}

/** The dot: the agent's mark (`agentMark`), with what is behind it in words —
 * how it is down, or what it said and when. One up that said nothing says
 * why it cannot, when it cannot. An unconnected agent has no lane to report
 * on, so the two never compete in practice — the agent's word still goes
 * first, being the fresher fact. */
function headerStatus(
  activity: ActivityBadge | null,
  reach: AgentLifecycle | null,
  unconnected: UnconnectedLaunch | undefined,
  now: number,
): PaneHeaderView["status"] {
  if (reach?.kind === "unconfirmed") {
    return { tone: "stopped", label: "Unknown", tooltip: "Process status is unconfirmed" };
  }
  if (reach?.kind === "restarting") return { tone: "starting", label: "Restarting", tooltip: "Restarting" };
  if (reach?.kind === "stopping") return { tone: "stopped", label: "Stopping", tooltip: "Stopping" };
  if (reach?.kind === "suspending") return { tone: "stopped", label: "Suspending", tooltip: "Suspending" };
  if (reach?.kind === "closing") return { tone: "stopped", label: "Closing", tooltip: "Closing" };
  if (reach?.kind === "suspended") return { tone: "stopped", label: "Suspended", tooltip: "Suspended" };
  if (isAgentDown(reach)) {
    return { tone: "stopped", label: "Stopped", tooltip: `Stopped — this agent ${AGENT_DOWN_WORDS[reach.kind]}` };
  }
  const mark = agentMark(reach, activity ? { state: activity.tone } : undefined);
  if (mark === "starting") return { tone: "starting", label: "Starting", tooltip: "Starting" };
  if (activity) {
    return {
      tone: activity.tone,
      label: activity.label,
      tooltip: `${activity.label}${activity.detail ? ` — ${activity.detail}` : ""} · ${formatAge(activity.at, now)}`,
    };
  }
  if (!unconnected) return { tone: "started", label: "Idle", tooltip: "Idle" };
  const view = unconnectedLaunchView(unconnected);
  return { tone: "unconnected", label: view.label, tooltip: `${view.label} — ${view.reason}` };
}

export function paneHeaderView(input: PaneHeaderInput): PaneHeaderView {
  const { activity, reach, unconnected, now, ctxPct, paneLive, team, showTeamName } = input;
  return {
    status: headerStatus(activity, reach, unconnected, now),
    stateWord: activity && reach?.kind === "running" && needsPerson(activity.tone) ? activity.label : null,
    role: team
      ? {
          text: showTeamName ? `${team.role} · ${team.name}` : team.role,
          title: teamBadgeTitle(team.name, team.role),
        }
      : null,
    ctx:
      ctxPct !== undefined && paneLive
        ? {
            label: `${Math.ceil(ctxPct)}%`,
            title: `Context ${Math.ceil(ctxPct)}% used`,
            level: contextLevel(ctxPct),
          }
        : null,
  };
}

/** The header's words that are not about the agent's state. */
export const PANE_HEADER_WORDS = {
  /** The dim mark between the title and the role. */
  separator: "·",
  renameField: "Rename agent",
  renameHint: "Double-click to rename",
} as const;

/** The header's window controls, decided: minimize only while the pane is
 * not maximized and can be minimized; Keep on the stage only for a pane on
 * loan to the maximize; maximize/restore only when the pane is not alone on
 * the grid; close always. */
export interface PaneControlsView {
  minimize: { tip: string; label: string } | null;
  /** Keep on the stage: a word, not a glyph — the one control that says
   * what it keeps. */
  keep: { tip: string; label: string } | null;
  /** Maximize, or restore when already maximized. */
  spotlight: { tip: string; label: string; restore: boolean } | null;
  close: { label: string };
}

/** What a pane's window controls and its header's menu are decided from. */
export interface PaneWindowInput {
  canStop?: boolean;
  canResumeOnRestart?: boolean;
  title: string;
  /** Maximized: shown alone. */
  focused: boolean;
  /** The only member on the grid. */
  solo: boolean;
  /** Why it may not be minimized (`minimizeRefusal`) — null when it may. */
  minimize: MinimizeRefusal | null;
  /** On loan to the maximize (`onLoan`): shown into it, still hidden by
   * its reason, so the maximize's end puts it back on the shelf. */
  keep: boolean;
  /** The task its agent is on, or null. */
  task: string | null;
  /** Its title is being renamed. */
  renaming: boolean;
}

/** What a line of the header's menu does. */
export type PaneAct = "openTask" | "maximize" | "minimize" | "stop" | "restart" | "close";

/** A line of the header's menu: its act, its words, and — when it is
 * greyed — why. */
export interface PaneMenuLine {
  act: PaneAct;
  label: string;
  refusal: string | null;
}

/** A pane's window, decided: its header's controls, and the menu a right
 * click on its header opens, at any width — what a narrow header's controls
 * lose, its menu keeps. */
export interface PaneWindowView {
  controls: PaneControlsView;
  /** Whether a right click on the header opens its menu: not while its
   * title is being renamed — the rename's field holds the bar. */
  menuOpens: boolean;
  menu: readonly PaneMenuLine[];
  /** What the menu is called to a screen reader. */
  menuLabel: string;
}

/** The words of the window's acts — one table, so a control and its menu
 * line cannot name an act two ways. */
const WINDOW_WORDS = {
  maximize: "Maximize",
  restore: "Restore",
  minimize: "Minimize",
  minimizeTip: "Minimize agent",
  close: "Close",
  keep: "Keep on the stage",
  /** Why a pane alone on the grid is not maximized. */
  fills: "Already fills the stage",
} as const;

/**
 * A pane's window controls and its header's menu.
 *
 * The minimize control shows only while the pane may be minimized and is
 * not maximized; the menu's Minimize is there for every pane, greyed with
 * the rule's own words when it may not be (`minimizeRefusalText`) — a
 * maximized pane may be: minimizing it ends the maximize. Maximize, or
 * Restore when maximized, is no control on a pane alone on the grid, and a
 * greyed line in the menu. Close always. The task its agent is on is opened
 * from the menu's first line, as by the header's chip, which a narrow header
 * drops. A pane on loan to the maximize is
 * offered Keep on the stage, a control and no line: it is the pane's
 * offer while the loan lasts, not an act of every pane's window.
 */
export function paneWindowView(input: PaneWindowInput): PaneWindowView {
  const { title, focused, solo, minimize, keep, task, renaming } = input;
  const spotlight = focused ? WINDOW_WORDS.restore : WINDOW_WORDS.maximize;
  return {
    controls: {
      minimize: minimize === null && !focused ? { tip: WINDOW_WORDS.minimizeTip, label: `${WINDOW_WORDS.minimize} ${title}` } : null,
      keep: keep ? { tip: `Keep ${title} on the stage once the maximize ends`, label: WINDOW_WORDS.keep } : null,
      spotlight: solo ? null : { tip: spotlight, label: `${spotlight} ${title}`, restore: focused },
      close: { label: `${WINDOW_WORDS.close} ${title}` },
    },
    menuOpens: !renaming,
    menu: [
      ...(task === null ? [] : [{ act: "openTask" as const, label: `Open ${task}`, refusal: null }]),
      { act: "maximize", label: spotlight, refusal: solo ? WINDOW_WORDS.fills : null },
      { act: "minimize", label: WINDOW_WORDS.minimize, refusal: minimize === null ? null : minimizeRefusalText(minimize) },
      ...(input.canResumeOnRestart ? [{ act: "restart" as const, label: "Restart agent", refusal: null }] : []),
      ...(input.canStop ? [{ act: "stop" as const, label: "Stop agent", refusal: null }] : []),
      { act: "close", label: WINDOW_WORDS.close, refusal: null },
    ],
    menuLabel: `${title} actions`,
  };
}

/** A press on a pane's header: its button, whether Control is held, and
 * where it fell — on one of the header's controls (`onControl`), or in the
 * field its name is renamed in (`inRename`). */
export interface HeaderPress {
  button: number;
  ctrlKey: boolean;
  onControl: boolean;
  inRename: boolean;
}

/** Whether a press on a pane's header is the one that opens its menu — the
 * right button, or the left with Control, as macOS has it — and so leaves
 * the page's focus where it is: let go, the menu puts the focus back where
 * it found it, and the keys with it. Any other press is the tile's. */
export function opensHeaderMenu(press: Pick<HeaderPress, "button" | "ctrlKey">): boolean {
  return press.button === 2 || (press.button === 0 && press.ctrlKey);
}

/** What a press on a pane's header does: opens its menu; types in its name's
 * field; works one of its controls; or grabs the tile. */
export type HeaderPressAct = "menu" | "rename" | "control" | "grab";

/**
 * What a press on a pane's header does. The press itself selects nothing
 * and moves no focus — the keyboard stays where it is — but in the field a
 * name is renamed in:
 *
 * - `menu` — the press that opens the menu (`opensHeaderMenu`), wherever it
 *   falls: the menu, let go, puts the focus back where it found it;
 * - `rename` — in the name's field: the field takes the focus, as a field
 *   does;
 * - `control` — on a control: the control does its act by its click, and
 *   the selection stays where it is;
 * - `grab` — anywhere else on the header: the tile is grabbed to be moved,
 *   which the drag manager starts from the left button alone, and selected
 *   by its click if it is never moved.
 */
export function headerPressAct(press: HeaderPress): HeaderPressAct {
  if (opensHeaderMenu(press)) return "menu";
  if (press.inRename) return "rename";
  if (press.onControl) return "control";
  return "grab";
}

/** How a pane's title says where the keys go: as it is, dimmed, bold, or
 * bold and dashed. */
export type KeyboardMark = "plain" | "dim" | "here" | "away";

/** The classes a pane's title wears for its mark: its own, and the mark's
 * modifier — none as it is. */
export function paneTitleClass(mark: KeyboardMark): string {
  return mark === "plain" ? "pane__title" : `pane__title pane__title--${mark}`;
}

/** What a pane's keyboard mark is decided from: where its terminal stands
 * for the keyboard — its hole's input, on screen, selected, nothing
 * covering it — and the facts that say whether the keys went elsewhere. */
export interface KeyboardMarkInput extends PaneKeyboardState {
  /** The window has the keyboard: the person is not in another app. */
  windowFocused: boolean;
  /** The page's focus is inside the pane — not in a field of the page or
   * of a docked panel, nor nowhere. */
  focusInside: boolean;
  /** It stands alone on its grid (`aloneOnGrid`). */
  alone: boolean;
}

/**
 * How a pane's title says where the keys go. With fewer than two on the
 * grid there is nothing to tell apart: plain. Any but the selected pane is
 * dim. The selected pane is `here` while the keys reach it, else `away` —
 * they went to a dialog, a covering dock, a field of the page or another
 * app.
 *
 * A pane with an input takes the keyboard into it itself (`holdsKeyboard`),
 * so the keys reach it while it holds the keyboard, the window has it and
 * the page's focus stayed inside it. A pane with none — starting, asleep —
 * has nowhere for the keys to go inside it, and nothing to have lost them
 * to but the window and what covers the stage.
 */
export function keyboardMark(pane: KeyboardMarkInput): KeyboardMark {
  if (pane.alone) return "plain";
  if (!pane.selected) return "dim";
  const reached = pane.input ? holdsKeyboard(pane) && pane.focusInside : pane.keyboardFocusEnabled;
  return reached && pane.windowFocused ? "here" : "away";
}

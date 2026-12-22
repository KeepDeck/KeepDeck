import type { LimitsStanding } from "../../ipc/generated/limits/LimitsStanding";
import type { WindowStanding } from "../../ipc/generated/limits/WindowStanding";
import type { UsageReply } from "../../ipc/generated/usage/UsageReply";
import type { UsageStepLength } from "../../ipc/generated/usage/UsageStepLength";
import type { UsageWindow } from "../../ipc/generated/usage/UsageWindow";
import { panelWindows, reportedAgents, windowNames, type ReportedAgent } from "../usage/limitWindows";
import { DAY_MS } from "./calendar";
import { windowsOf, type Answered } from "./usageQuestions";

/**
 * The Limits tab's rows: each provider's windows, as the core tells them,
 * beside what this machine used inside each, as the core answers it. The two
 * stay apart as such: neither is ever worked out from the other.
 */

export type WindowQuestion = Answered<"window">["question"];

/** Bounds that moved by less ask nothing anew: some providers tell a reset
 * by the time left, so it moves by seconds with every reading. */
const ASK_ANEW_MS = 60_000;
/** Within this the bounds are still those of the same window: what was
 * answered for it stands until it is answered anew. */
const SAME_WINDOW_MS = 10 * 60_000;

/** A half-open stretch of time, `[from, to)`. */
export interface Span {
  from: number;
  to: number;
}

export interface LimitRow {
  window: WindowStanding;
  /** Told apart from the others of its agent. */
  name: string;
  /** From the window's beginning to its reset; null for one that is over —
   * where the present one lies is not known — or that says too little. */
  span: Span | null;
  /** What this machine used in it, by the bounds it was asked for. Null while
   * that is not known, and for a window nothing is asked of. */
  used: Answered<"window"> | null;
}

/** One provider's card. */
export interface LimitGroup {
  agent: ReportedAgent;
  /** The account's own windows first, shortest first. */
  rows: LimitRow[];
}

/** What the chart's grid is cut in: days of the reader's calendar for a window
 * of two days or more, hours for a shorter one. By the page itself, for the
 * grid is drawn before the core has answered what was used; what the hover
 * card says of a step goes by the answer. */
export function windowSteps(span: Span): UsageStepLength {
  return span.to - span.from >= 2 * DAY_MS ? "day" : "hour";
}

/** Every provider with something to show — a window, or money beyond its
 * plan; a name over nothing would hide that no provider has reported. */
export function limitGroups(standing: LimitsStanding, reply: UsageReply | null): LimitGroup[] {
  const answers = windowsOf(reply);
  return reportedAgents(standing).flatMap((agent) => {
    const { windows, extraUsage } = agent.account;
    if (windows.length === 0 && extraUsage === undefined) return [];
    const nameOf = windowNames(windows);
    const rows = panelWindows(windows).map((window): LimitRow => {
      const asked = questionOf(window);
      const used = asked && nearest(answers, ({ question }) => question, asked, SAME_WINDOW_MS);
      return { window, name: nameOf(window, "long"), span: spanOf(window), used };
    });
    return [{ agent, rows }];
  });
}

/** What to ask of the windows on show, one question each; `asked` is what was
 * asked last. The same array while there is nothing to ask anew. */
export function windowQuestions(standing: LimitsStanding | null, asked: readonly WindowQuestion[]): readonly WindowQuestion[] {
  const wanted = reportedAgents(standing).flatMap(({ account }) => account.windows.map(questionOf)).filter((question) => question !== null);
  const next = wanted.map((question) => nearest(asked, (before) => before, question, ASK_ANEW_MS) ?? question);
  return next.length === asked.length && next.every((question, index) => question === asked[index]) ? asked : next;
}

function spanOf({ over, beginsAt, resetsAt }: WindowStanding): Span | null {
  return over || beginsAt === null || resetsAt === null ? null : { from: beginsAt, to: resetsAt };
}

/** None for a window without a span, and for one of a model or bucket: it
 * cannot claim all of this machine's usage as its own. */
function questionOf(window: WindowStanding): WindowQuestion | null {
  const span = spanOf(window);
  return span === null || window.scope !== undefined ? null : { kind: "window", agent: window.agent, ...span };
}

/** The one of `all` whose window is nearest to `wanted`, if both its bounds
 * are less than `within` away: two limits of one agent may be alike. */
function nearest<T>(all: readonly T[], windowOf: (each: T) => UsageWindow, wanted: UsageWindow, within: number): T | null {
  const away = (each: T) => {
    const { agent, from, to } = windowOf(each);
    return agent === wanted.agent ? Math.max(Math.abs(from - wanted.from), Math.abs(to - wanted.to)) : Infinity;
  };
  return all.reduce<T | null>((best, each) => (away(each) < (best === null ? within : away(best)) ? each : best), null);
}

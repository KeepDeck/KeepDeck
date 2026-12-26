/**
 * Messages waiting for an opencode pane, in the shape its courier accepts.
 *
 * Every other CLI here answers this question with the JSON its own HOOK
 * prints, because a hook is all it has: a short-lived process whose stdout
 * the CLI reads once. opencode has something better — a plugin that lives
 * inside the agent and holds its server client — so the answer is not hook
 * output at all. It is an instruction to the courier, which then puts the
 * words into the session itself.
 *
 * That is why the payload splits. The two halves are delivered differently
 * and only the deck knows which is which:
 *
 *   context   the pane's role when the host repeats it, and the standing
 *             brief — where this pane stands, who its teammates are. It must simply BE in the conversation from now on, and
 *             must not start a turn: nothing was said to anybody.
 *   prompt    somebody's words. They are worth a turn, because a message
 *             nobody reads until the next time the user happens to type is
 *             not delivered in any sense that matters.
 *
 * The courier decides HOW each lands (see mail-courier.js) — this file only
 * says which is which. The shared formatter gives the host briefing and
 * the quoted messages their respective frames.
 */
import {
  asNonEmptyString,
  frameTeammateMail,
  type DeliverableMail,
  type MailChannel,
  type MailReplyRenderer,
} from "@keepdeck/plugin-api";

/** The courier's ask at a turn's edges — a session's start, the user
 * sending, the turn's end, the deck's wake. The courier sends it and nothing
 * else does: the session reporter beside it reports facts and asks nothing,
 * which is exactly why the two are separate components. */
export const MAIL_ASK_EVENT = "mail.ask";

/** The courier's ask after a tool call, while the turn runs — opencode's
 * counterpart of claude's `PostToolBatch` and codex's `PostToolUse`. Without
 * it a working opencode pane received nothing until its turn ended: the deck
 * holds a working pane rather than wake it, on the strength of a boundary
 * that, for this agent, was the turn's end alone. */
export const MAIL_TOOL_ASK_EVENT = "mail.ask.tool";

/** Whether `event` is one of the courier's asks. */
export const isMailAsk = (event: string): boolean =>
  event === MAIL_ASK_EVENT || event === MAIL_TOOL_ASK_EVENT;

/** The payload version the courier reads. It is bumped when the SHAPE
 * changes, so a courier from an older KeepDeck (a pane spawned before an
 * update, still running) can tell an answer it cannot read from one that
 * happens to be empty. */
export const MAIL_REPLY_VERSION = 1;

/** opencode's mail channels, both the courier's own ask and one delivery
 * protocol: at a turn's edges (idle is the turn's end, so the deck may hold
 * mail for a working pane), and after each tool call mid-turn (which is what
 * holding it is waiting for). */
export const OPENCODE_MAIL_CHANNELS: readonly MailChannel[] = [
  { event: MAIL_ASK_EVENT, atTurnEnd: true },
  { event: MAIL_TOOL_ASK_EVENT, atTurnEnd: false },
];

/** The conversation an ask will write into, for the role the host repeats
 * there. An older courier names none, and gets none. `roleMissing` is the
 * courier's proof that this conversation's requests carry no system role. */
export function opencodeRoleContext(event: Record<string, unknown>) {
  if (typeof event.type !== "string" || !isMailAsk(event.type)) return null;
  const conversation = asNonEmptyString(event.session);
  if (!conversation) return null;
  return { conversation, compacted: typeof event.compacted === "number", ...(event.roleMissing === true && { installed: false as const }) };
}

export const renderOpencodeMail: MailReplyRenderer = ({ event, messages, waiting, role }) => {
  // Not our question. Nothing else asks today; refusing by name is what
  // keeps that true — a future reporter armed to ask would otherwise be
  // handed courier instructions it has no idea what to do with.
  if (typeof event.type !== "string" || !isMailAsk(event.type)) return null;
  const standing = messages.filter((mail: DeliverableMail) => mail.standing);
  const traffic = messages.filter((mail: DeliverableMail) => !mail.standing);
  const context = frameTeammateMail(standing, traffic.length > 0 ? 0 : waiting);
  return JSON.stringify({
    v: MAIL_REPLY_VERSION,
    // By itself: the courier writes it into the conversation it named, and
    // nowhere else when that fails.
    ...(role ? { role } : {}),
    // The count rides with the traffic when there is any, and with the
    // briefing when there is not. A batch can be standing-only — the
    // character budget cuts after the first message is taken, and a fat
    // re-brief fills it — and putting the count solely on the half that may
    // be missing is how the one CLI that splits its answer loses the signal
    // the field exists to carry.
    ...(context ? { context } : {}),
    ...(traffic.length > 0 ? { prompt: frameTeammateMail(traffic, waiting) } : {}),
  });
};

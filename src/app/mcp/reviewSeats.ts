import type { BuiltinAccess } from "./builtinAccess";
import type { BuiltinCaller } from "./builtinToolCatalog";
import { publishReviewSeats, type ReviewSeat } from "../../ipc/mcpBridge";
import { log } from "../../ipc/log";

type Row = { seat: ReviewSeat; activation: symbol; member: object; conversation: string | null };

/** Host placement is independent of every Git view. The Rust owner checks
 * each assignment, terminal and team directory against lifecycle again. */
export function reviewSeats(page: number, access: BuiltinAccess, publish = publishReviewSeats) {
  let sequence = 0;
  let rows = new Map<string, Row>();
  let disposed = false;
  let retry: ReturnType<typeof setTimeout> | undefined;
  let failures = 0;
  let sending = false;
  // Retry only the latest publication. Re-read all grants on each attempt:
  // a delayed transport failure must never revive a departed assignment.
  const delays = [500, 2000, 8000];
  function send() {
    clearTimeout(retry);
    retry = undefined;
    const attempt = ++sequence;
    sending = true;
    void publish(page, attempt, Array.from(rows.values(), row => row.seat)).then(() => {
      if (sequence !== attempt) return;
      sending = false;
      failures = 0;
    }).catch(() => {
      if (sequence !== attempt || disposed) return;
      sending = false;
      log.warn("web:mcp", "review access update failed");
      const delay = delays[failures++];
      if (delay !== undefined) retry = setTimeout(() => {
        retry = undefined;
        refresh();
      }, delay);
    });
  }
  function refresh() {
    if (disposed) return;
    const next = new Map<string, Row>();
    const activation = access.activation("keepdeck.git");
    if (activation) for (const workspace of access.workspaces()) {
      if (workspace.archived) continue;
      for (const pane of workspace.panes) {
        const session = access.liveSession(pane.id);
        const { teamId, assignmentUuid, role, roleId } = pane.team;
        if (!assignmentUuid || session === null || access.reachOf(pane.id)?.kind !== "running") continue;
        const old = rows.get(pane.id);
        const conversation = pane.session?.id ?? null;
        const shared = access.shared(pane.id);
        const panel = access.panel?.(pane.id);
        if (old && old.activation === activation && old.member === pane.team && old.conversation === conversation &&
          old.seat.session === session && old.seat.instance === workspace.instance && old.seat.workspace === workspace.id &&
          old.seat.team === teamId && old.seat.assignment === assignmentUuid && old.seat.role === role &&
          old.seat.roleId === roleId && old.seat.shared === shared && old.seat.panel === panel) {
          next.set(pane.id, old);
        } else {
          next.set(pane.id, { activation, member: pane.team, conversation, seat: { pane: pane.id, session,
            workspace: workspace.id, instance: workspace.instance, team: teamId, assignment: assignmentUuid,
            role, roleId, shared, panel, epoch: crypto.randomUUID() } });
        }
      }
    }
    const unchanged = sequence && next.size === rows.size && [...next].every(([id, row]) => rows.get(id) === row);
    if (unchanged) {
      // After the bounded retries, a fresh signal can restart delivery.
      if (sending || !failures || retry !== undefined) return;
      if (failures > delays.length) failures = 0;
    } else {
      failures = 0;
      rows = next;
    }
    send();
  }
  return {
    refresh,
    epoch(caller: BuiltinCaller) {
      const row = rows.get(caller.paneId);
      const seat = row?.seat;
      return row && seat && row.activation === access.activation("keepdeck.git") && seat.session === caller.session &&
        seat.assignment === caller.assignmentUuid && seat.instance === caller.workspaceInstance &&
        seat.workspace === caller.workspaceId && seat.team === caller.teamId && seat.role === caller.role &&
        seat.roleId === caller.roleId && row.conversation === caller.conversation ? seat.epoch : undefined;
    },
    dispose() {
      if (disposed) return;
      disposed = true;
      rows.clear();
      send();
    },
  };
}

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
  function send() {
    void publish(page, ++sequence, Array.from(rows.values(), row => row.seat))
      .catch(() => log.warn("web:mcp", "review access update failed"));
  }
  function refresh() {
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
    if (sequence && next.size === rows.size && [...next].every(([id, row]) => rows.get(id) === row)) return;
    rows = next;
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
      rows.clear();
      send();
    },
  };
}

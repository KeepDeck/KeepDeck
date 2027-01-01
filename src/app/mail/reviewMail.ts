import { createReviewFeed } from "../reviewFeed";
import type { Workspace } from "../../domain/deck";
import { reviewMail, type ReviewInbox } from "../../ipc/reviewMail";
import { reviewMailBody } from "../../presentation/reviewNoticeWords";
import type { MailManager, ReviewRoute } from "./mailManager";

type Address = Omit<ReviewInbox, "items" | "recent">;

export function createReviewMail(
  manager: () => MailManager | null,
  workspaces: () => readonly Workspace[],
  session: (pane: string) => number | null,
  port = reviewMail,
) {
  const routes = new Map<string, ReviewRoute>();
  const feed = createReviewFeed(port.changed, collect);

  function bind(key: string, address: Address): ReviewRoute {
    const { workspace, instance, team, pane, assignmentUuid } = address;
    const route: ReviewRoute = {
      session: address.session,
      current() {
        if (!feed.active() || routes.get(key) !== route || session(pane) !== route.session) return false;
        const seat = workspaces().find(ws => ws.id === workspace && ws.instance === instance)
          ?.panes.find(candidate => candidate.id === pane);
        return seat?.team.teamId === team && seat.team.assignmentUuid === assignmentUuid;
      },
      async delivered() {
        try {
          return new Set(await port.delivered(key));
        } catch {
          return null;
        }
      },
    };
    routes.set(key, route);
    return route;
  }

  async function collect() {
    const keys = new Set(await port.routes());
    if (!feed.active()) return;
    for (const key of routes.keys()) if (!keys.has(key)) routes.delete(key);
    for (const key of keys) {
      if (!feed.active()) return;
      const packet = await port.inbox(key).catch(() => null);
      if (!feed.active()) return;
      if (!packet) continue;
      const { items, recent = [], ...address } = packet;
      const route = routes.get(key) ?? bind(key, address);
      function accept(item: ReviewInbox["items"][number], mode: "history" | "unread") {
        if (!route.current()) return;
        const link = { workspace: address.workspace, review: item.review, publication: item.publication };
        return manager()?.acceptReview(address.pane, route, item.id, link, reviewMailBody(item.number, item.round, item.message), mode);
      }
      // Restore newest first, only into free slots. Pending mail can evict
      // history. A restored link never triggers another receipt.
      for (const item of recent) {
        if (!accept(item, "history")) break;
      }
      for (const item of items) {
        const accepted = accept(item, "unread");
        if (accepted === undefined || !route.current()) break;
        await port.received(key, item, accepted).catch(() => {});
      }
    }
  }

  return {
    refresh: feed.refresh,
    start: feed.start,
    dispose() {
      feed.dispose();
      routes.clear();
    },
  };
}

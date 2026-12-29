import { createReviewFeed } from "./reviewFeed";
import type { NotificationSource } from "../domain/notifications";
import { isWorkspaceInstance } from "../domain/workspaceInstance";
import type { GitTarget } from "../ipc/generated/gitOperations/GitTarget";
import { reviewNotices, type ReviewScope } from "../ipc/reviewNotices";
import { publishedReview, reviewPublished, reviewTitle, reviewUnavailable } from "../presentation/reviewNoticeWords";
import type { NotificationCenter } from "./notificationCenter";
import { getSettings, subscribeSettings } from "./settingsManager";

interface Selection extends ReviewScope {
  target: GitTarget;
  current(): boolean;
}

type ReviewSource = Extract<NotificationSource, { type: "review" }>;

export function createReviewNotices(notify: NotificationCenter["notify"], port = reviewNotices) {
  let selected: Selection | undefined;
  let unsubscribe: (() => void) | undefined;
  const feed = createReviewFeed(port.changed, async () => {
    if (selected) await read(selected);
  });
  // Accepted locally, still waiting for the store. A lost receipt should
  // not bring a read or dismissed notification back to the bell.
  const unconfirmed = new Set<string>();

  const live = (scope: Selection) => feed.active() && selected === scope && scope.current();

  async function read(scope: Selection) {
    const { workspace: id, instance } = scope.target;
    if (!isWorkspaceInstance(instance) || !getSettings() || !live(scope)) return;
    for (const item of await port.pending(scope)) {
      if (!live(scope)) return;
      const { review, publication, number } = item;
      const accepted = unconfirmed.has(item.id) || await notify({
        source: { type: "review", workspace: { id, instance }, review, publication, number },
        title: reviewTitle(number),
        body: reviewPublished,
        tag: "review:" + item.id,
      });
      if (accepted) unconfirmed.add(item.id);
      if (!live(scope)) return;
      await port.received(scope, item, accepted);
      unconfirmed.delete(item.id);
    }
  }

  return {
    select(scope: Selection) {
      selected = scope;
      feed.refresh();
    },
    start() {
      if (unsubscribe) return;
      let prefs = getSettings()?.notifications;
      unsubscribe = subscribeSettings(() => {
        const next = getSettings()?.notifications;
        const changed = next?.enabled !== prefs?.enabled || next?.mode !== prefs?.mode;
        prefs = next;
        if (changed) feed.refresh();
      });
      feed.start();
    },
    async open(source: ReviewSource, show: (title: string, text: string) => void) {
      const scope = selected;
      const title = reviewTitle(source.number);
      if (!scope || !live(scope) || scope.target.workspace !== source.workspace.id
        || scope.target.instance !== source.workspace.instance) {
        show(title, reviewUnavailable);
        return;
      }
      const messages = await port.open(scope, source).catch(() => null);
      if (live(scope)) show(title, messages ? publishedReview(messages) : reviewUnavailable);
    },
    dispose() {
      feed.dispose();
      unsubscribe?.();
      unsubscribe = undefined;
      selected = undefined;
      unconfirmed.clear();
    },
  };
}

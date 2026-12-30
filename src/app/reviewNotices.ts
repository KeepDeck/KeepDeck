import { createReviewFeed } from "./reviewFeed";
import type { NotificationSource } from "../domain/notifications";
import { isWorkspaceInstance } from "../domain/workspaceInstance";
import type { GitTarget } from "../ipc/generated/gitOperations/GitTarget";
import { reviewNotices, type NoticeThread, type ReviewChoice, type ReviewTask, type ReviewScope } from "../ipc/reviewNotices";
import { reviewPublished, reviewTitle } from "../presentation/reviewNoticeWords";
import type { NotificationCenter } from "./notificationCenter";
import { getSettings, subscribeSettings } from "./settingsManager";

export type { NoticeThread, ReviewChoice } from "../ipc/reviewNotices";

interface Selection extends ReviewScope {
  target: GitTarget;
  current(): boolean;
}

type ReviewSource = Extract<NotificationSource, { type: "review" }>;

export interface ReviewDestination {
  /** Local identity only. It can't open a review or authorize a request. */
  selection: symbol;
  workspace: ReviewSource["workspace"];
  number: number;
  choices: ReviewChoice[];
  current(): boolean;
  subscribe(listener: () => void): () => void;
  link(id: string, task: ReviewTask): Promise<boolean | "unavailable">;
  thread(id: string, after: number): Promise<NoticeThread | null>;
}

export function createReviewNotices(notify: NotificationCenter["notify"], port = reviewNotices) {
  let selected: Selection | undefined;
  let selection = Symbol();
  let opening = 0;
  const listeners = new Set<() => void>();
  function subscribe(listener: () => void) {
    listeners.add(listener);
    return () => { listeners.delete(listener); };
  }
  function replaceScope(scope: Selection | undefined) {
    selected = scope;
    selection = Symbol();
    opening++;
    for (const listener of listeners) listener();
  }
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
      try {
        await port.received(scope, item, accepted);
        unconfirmed.delete(item.id);
      } catch {
        // Retry this receipt on the next wake. Other reviews are independent.
      }
    }
  }

  return {
    visibility: {
      subscribe,
      current: (id: symbol) => id === selection && !!selected && live(selected),
    },
    select(scope: Selection) {
      replaceScope(scope);
      feed.refresh();
      return () => { if (selected === scope) replaceScope(undefined); };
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
    async open(source: ReviewSource, show: (review: ReviewDestination | null) => void) {
      const scope = selected;
      const turn = ++opening;
      if (!scope || !live(scope) || scope.target.workspace !== source.workspace.id
        || scope.target.instance !== source.workspace.instance) {
        show(null);
        return;
      }
      const choices = await port.open(scope, source).catch(() => null);
      if (turn !== opening || !live(scope)) return;
      if (!choices?.length) return show(null);
      show({
        selection,
        workspace: source.workspace,
        number: source.number,
        choices,
        current: () => live(scope),
        subscribe,
        async link(id, task) {
          if (!live(scope)) return false;
          return port.link(scope, source, id, task).then(
            (receipt): boolean | "unavailable" => live(scope) && (receipt && !receipt.available ? "unavailable" : true),
            () => false,
          );
        },
        async thread(id, after) {
          if (!live(scope)) return null;
          const page = await port.thread(scope, source, id, after).catch(() => null);
          return live(scope) ? page : null;
        },
      });
    },
    dispose() {
      feed.dispose();
      unsubscribe?.();
      unsubscribe = undefined;
      replaceScope(undefined);
      unconfirmed.clear();
    },
  };
}

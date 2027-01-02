import type { ReviewDraft } from "@keepdeck/plugin-api";

/** One opening of Finish review. Selection records exact saved versions. */
export class FinishReviewSelection {
  private available = new Map<string, number>();
  private opened = new Map<string, number>();
  private selected = new Map<string, number>();
  private excluded = new Map<string, number>();
  private listeners = new Set<() => void>();

  constructor(drafts: readonly ReviewDraft[], previous?: FinishReviewSelection) {
    for (const draft of drafts) {
      const id = draft.message.messageId;
      this.opened.set(id, draft.version);
      if (drafts.length > 1 && previous?.excluded.get(id) === draft.version) this.excluded.set(id, draft.version);
      else this.selected.set(id, draft.version);
    }
    this.available = this.opened;
  }

  subscribe = (listener: () => void) => {
    this.listeners.add(listener);
    return () => { this.listeners.delete(listener); };
  };

  count = () => this.selected.size;

  versions(): ReadonlyMap<string, number> {
    return this.selected;
  }

  includes(id: string, version: number) {
    return this.selected.get(id) === version;
  }

  changeSinceOpen(id: string, version: number) {
    const opened = this.opened.get(id);
    return opened === undefined ? "new" : opened !== version ? "changed" : undefined;
  }

  updateAvailable(drafts: readonly ReviewDraft[]) {
    const previousCount = this.count();
    this.available = new Map(drafts.map(draft => [draft.message.messageId, draft.version]));
    for (const [id, version] of this.selected) {
      if (this.available.get(id) !== version) this.selected.delete(id);
    }
    if (previousCount !== this.count()) this.emit();
  }

  set(id: string, version: number, picked: boolean) {
    if (this.available.get(id) !== version || this.includes(id, version) === picked) return;
    if (picked) {
      this.selected.set(id, version);
      this.excluded.delete(id);
    } else {
      this.selected.delete(id);
      this.excluded.set(id, version);
    }
    this.emit();
  }

  private emit() {
    for (const listener of this.listeners) listener();
  }
}

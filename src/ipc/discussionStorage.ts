import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import type { DiscussionStorage, StorageLimits } from "../domain/settings/discussionStorage";

export const discussionStorage = {
  cleaned: (refresh: () => void) => listen<null>("discussion-storage-cleaned", refresh),
  read: () => invoke<DiscussionStorage>("discussion_storage", { request: { kind: "read" } }),
  set: (version: number, limits: StorageLimits) =>
    invoke<DiscussionStorage>("discussion_storage", { request: { kind: "set", version, limits } }),
};

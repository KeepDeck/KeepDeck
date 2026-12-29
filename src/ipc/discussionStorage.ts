import { invoke } from "@tauri-apps/api/core";
import type { DiscussionStorage, StorageLimits } from "../domain/settings/discussionStorage";

export const discussionStorage = {
  read: () => invoke<DiscussionStorage>("discussion_storage", { request: { kind: "read" } }),
  set: (version: number, limits: StorageLimits) =>
    invoke<DiscussionStorage>("discussion_storage", { request: { kind: "set", version, limits } }),
};

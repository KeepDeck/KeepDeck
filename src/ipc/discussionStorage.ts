import { invoke } from "@tauri-apps/api/core";

export interface StorageLimits {
  workspaceMib: number;
  profileMib: number;
}

export interface Budget {
  used: number;
  level: "normal" | "warning" | "reserved" | "full";
}

export interface DiscussionStorage {
  version: number;
  limits: StorageLimits;
  warningPercent: number;
  reservePercent: number;
  profile: Budget;
  workspaces: { workspace: string; budget: Budget }[];
  databaseBytes: number;
  freePages: number;
  pageBytes: number;
}

export const discussionStorage = {
  read: () => invoke<DiscussionStorage>("discussion_storage", { request: { kind: "read" } }),
  set: (version: number, limits: StorageLimits) =>
    invoke<DiscussionStorage>("discussion_storage", { request: { kind: "set", version, limits } }),
};

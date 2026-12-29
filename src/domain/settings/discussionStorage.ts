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

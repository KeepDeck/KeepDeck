/** Recent session activity grouped by folder. A repository's main checkout
 * includes sessions in its worktrees and subfolders. Times are in milliseconds.
 * The native session index returns the most recent folders first. */
export interface RecentFolder {
  root: string;
  sessions: number;
  lastAt: number;
}

/** The list as the native side answers it: the folders, and the home
 * folder their paths may be shown under (`~`). */
export interface RecentFolders {
  home: string | null;
  folders: RecentFolder[];
}

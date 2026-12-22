import type { Permission } from "../ipc/generated/banners/Permission";

/** Capabilities a view or its nearby hook asks the application to provide.
 * The app binds these once to native IPC; tests supply only the port they use. */

export interface ClipboardPort {
  writeText(text: string): Promise<void>;
  readText(): Promise<string>;
  readImageTempPath(): Promise<string | null>;
}

export interface ShellPort {
  openUrl(url: string): Promise<void>;
  listApplications(): Promise<string[]>;
}

export interface NotificationPermissionPort {
  /** What the OS allows now; never asks the person. */
  bannerPermission(): Promise<Permission>;
  /** Have the OS ask the person, and what it allows then. */
  askBannerPermission(): Promise<Permission>;
}

export interface DirectoryProbePort {
  probeWorktree(path: string): Promise<{ exists: boolean }>;
}

export interface WindowPointerPort {
  pointerInWindow(): Promise<boolean | null>;
  pointerOnWindow(): Promise<{ x: number; y: number; pressed: boolean } | null>;
}

export interface HostLoggerPort {
  error(target: `web:${string}`, message: string): void;
  warn(target: `web:${string}`, message: string): void;
}

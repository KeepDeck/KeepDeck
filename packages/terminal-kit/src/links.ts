// Opening a link a terminal found under a click — a URL or a file path —
// and saying at the click what came of it. The terminal core finds the
// link; this opens it through the opener the surface hands in, so it is
// unit-testable without a terminal.

import type { PaneHint } from "./PaneHint";

/** What a link leads to: a web address, or a file's path. */
export type LinkKind = "url" | "path";

/**
 * Where link activation lands: cwd for relative paths, hints for feedback, and
 * — INVERTED for the kit — the open primitives themselves. The kit owns no
 * ipc: a consumer injects `openUrl`/`openPath` (the host binds its Tauri
 * ipc; a test hands in `vi.fn()`s), so the kit stays transport-agnostic.
 */
export interface TerminalLinkTarget {
  /** Working dir resolving relative path links; null resolves against the
   * app's cwd (the backend's default). */
  cwd: string | null;
  /** Transient in-surface feedback (the ⌘ affordance, a failed open),
   * anchored at surface-local coordinates. */
  showHint(hint: PaneHint): void;
  /** Open a URL in the user's default browser ([F14]). */
  openUrl(url: string): Promise<void>;
  /** Open a file path. A resolution may carry a `notice` — something the
   * opener wants said AT the click (e.g. a routing fallback) — which
   * `openLink` shows as a hint; plain `void` stays silent. */
  openPath(path: string): Promise<void | { notice?: string }>;
}

/**
 * A link's file path as a path to open: a relative one resolved against the
 * pane's `cwd`; absolute and `~`-paths as they are (the backend expands `~`).
 */
export function resolvePath(path: string, cwd: string): string {
  if (path.startsWith("/") || path.startsWith("~")) return path;
  return `${cwd.replace(/\/+$/, "")}/${path}`;
}

/**
 * Human message for a failed link open ([F16]). `open_path` rejects with the
 * structured `{ kind: "notFound", path }` when the file no longer exists
 * (checked backend-side, `~` already expanded) — name the path in that case.
 * Anything else (its `{ kind: "failed" }` variant, `open_url`'s plain-string
 * rejection) gets a generic line naming the clicked target. Narrows the
 * rejection structurally, so the wire type needs no ipc import here.
 */
export function openErrorHint(err: unknown, target: string): string {
  if (typeof err === "object" && err !== null && "kind" in err) {
    const e = err as { kind: unknown; path?: unknown };
    if (e.kind === "notFound" && typeof e.path === "string") {
      return `File not found: ${e.path}`;
    }
  }
  return `Couldn't open ${target}`;
}

/** A surface-local point a hint is anchored at. */
type HintPoint = Pick<PaneHint, "x" | "y">;

/** The hint a plain (or wrong-modifier) click on a link gets at `at`: how
 *  to open it — the ⌘ affordance is undiscoverable otherwise ([U8]). */
export function linkHint(at: HintPoint): PaneHint {
  return { text: "⌘-click to open", ...at };
}

/** Open a link where it leads — a URL in the browser, a file's path,
 *  relative to the surface's cwd, by `target`'s opener — and say at `at`, the
 *  surface-local point clicked, what came of it: a notice the opener gives,
 *  or why it failed. Every terminal surface opens its links through here. */
export function openLink(
  link: { kind: LinkKind; target: string },
  at: HintPoint,
  target: TerminalLinkTarget,
): void {
  const dest =
    link.kind === "url"
      ? link.target
      : resolvePath(link.target, target.cwd ?? "");
  const open =
    link.kind === "url" ? target.openUrl(dest) : target.openPath(dest);
  // Surface the failure — a deleted file, a bad URL — next to the link that
  // was clicked instead of swallowing it ([F16]); a successful open may still
  // carry a notice worth saying at the click (an opener routing fallback).
  open.then(
    (result) => {
      if (result && result.notice) target.showHint({ text: result.notice, ...at });
    },
    (err: unknown) => target.showHint({ text: openErrorHint(err, dest), ...at }),
  );
}

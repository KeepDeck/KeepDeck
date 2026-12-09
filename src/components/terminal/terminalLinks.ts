import type { Terminal } from "@xterm/xterm";
import {
  HINT_MS,
  linkHint,
  openLink,
  registerTerminalLinks as registerKitLinks,
  useTransient,
  type PaneHint,
  type TerminalLinkTarget as KitLinkTarget,
} from "@keepdeck/terminal-kit";
import { useRuntimePart } from "../../app/runtimeContext";
import type { HoleLinks } from "../../app/terminalSurface";
import type {
  FileOpenManager,
  FileOpenOutcome,
} from "../../app/fileOpenManager";

/** Where link activation lands: cwd for relative paths, hints for feedback.
 * The kit's provider takes URL opening on the target; the app binds that
 * capability before this wrapper sees it. */
export interface TerminalLinkTarget {
  /** Working dir resolving relative path links; null resolves against the
   * app's cwd (the backend's default). */
  cwd: string | null;
  /** Transient in-surface feedback (the ⌘ affordance, a failed open),
   * anchored at surface-local coordinates. */
  showHint(hint: PaneHint): void;
  openUrl(url: string): Promise<void>;
}

/** `target` with file paths opened by the app runtime's file-open chain
 * (plugin handlers first, the OS default app as the floor), its notice
 * said at the click. */
function withFileOpen(
  target: TerminalLinkTarget,
  fileOpen: FileOpenManager,
): KitLinkTarget {
  return {
    ...target,
    openPath: async (path) => linkOpenNotice(await fileOpen.open({ path })),
  };
}

/**
 * Cmd+click a URL or file path in the output to open it ([F14]/[F10]) —
 * shared by every host xterm surface (agent panes, the Run log). The
 * behaviour lives in @keepdeck/terminal-kit; this thin adapter is the host
 * call site that binds URLs to the browser and file paths to the
 * app runtime's file-open chain (plugin handlers first, the OS default app as the
 * floor). When a handler declined and the system opener took the file, the
 * click gets a hint saying so — routing never silently contradicts an
 * enabled in-app opener.
 */
export function registerTerminalLinks(
  term: Terminal,
  host: HTMLElement,
  target: TerminalLinkTarget,
  fileOpen: FileOpenManager,
): { dispose(): void } {
  return registerKitLinks(term, host, withFileOpen(target, fileOpen));
}

/**
 * The links of a terminal's hole, opened as an xterm surface opens its own:
 * the link a Cmd-click found — a URL in the browser, a path, relative to
 * `cwd`, through the app runtime's file-open chain — and a plain click on
 * one told how to open it. What comes of either is said in `hint`, the
 * hint the hole shows, for its while.
 */
export function useHoleLinks(cwd: string | null): {
  links: HoleLinks;
  hint: PaneHint | null;
} {
  const fileOpen = useRuntimePart("fileOpen");
  const { openUrl } = useRuntimePart("shell");
  const [hint, showHint] = useTransient<PaneHint>(HINT_MS);
  const target = withFileOpen({ cwd, showHint, openUrl }, fileOpen);
  return {
    hint,
    links: {
      open: (link, at) =>
        openLink({ kind: link.kind, text: link.target }, at, target),
      hint: (at) => showHint(linkHint(at)),
    },
  };
}

/** What the click should say for a chain outcome: an in-app handler declined
 * and the SYSTEM opener took the file → "Opened externally" (routing never
 * silently contradicts an enabled in-app opener); every other outcome —
 * handled in-app, or system with nothing registered — stays silent. Pure,
 * exported for its unit test: this one branch is the seam's whole behavior. */
export function linkOpenNotice(
  outcome: FileOpenOutcome,
): { notice: string } | undefined {
  return outcome.declined && outcome.via === "system"
    ? { notice: "Opened externally" }
    : undefined;
}

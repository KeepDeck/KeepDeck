import {
  HINT_MS,
  linkHint,
  openLink,
  useTransient,
  type PaneHint,
  type TerminalLinkTarget as KitLinkTarget,
} from "@keepdeck/terminal-kit";
import { useRef } from "react";
import { useRuntimePart } from "../../app/runtimeContext";
import type { HoleCalls } from "../../app/terminalSurface";
import type {
  FileOpenManager,
  FileOpenOutcome,
} from "../../app/fileOpenManager";

/** Where link activation lands: cwd for relative paths, hints for feedback.
 * The kit opens a URL through the target; the app binds that capability
 * before the hole's links see it. */
interface TerminalLinkTarget {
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
 * The links of a terminal's hole. A Cmd-click opens the one it found: a URL
 * in the browser, a path, relative to `cwd`, through the app runtime's
 * file-open chain, a task's number in the app itself. A plain click is told
 * how to open it. What comes of either is said in `hint`, the hint the hole
 * shows, for its while.
 */
export function useHoleLinks(cwd: string | null): {
  links: Pick<HoleCalls, "open" | "hint">;
  hint: PaneHint | null;
} {
  const fileOpen = useRuntimePart("fileOpen");
  const { openUrl } = useRuntimePart("shell");
  const openReference = useRuntimePart("openReference");
  const [hint, showHint] = useTransient<PaneHint | null>(HINT_MS);
  const latestHint = useRef(0);
  return {
    hint,
    links: {
      open: (link, at) => {
        // URLs and task references share the hint but bypass the file chain.
        const turn = ++latestHint.current;
        // What the click before came to is not this one's.
        showHint(null);
        if (link.kind === "reference") {
          const words = openReference(link.target);
          if (words !== null) showHint({ text: words, ...at });
        } else {
          const target = withFileOpen({
            cwd, openUrl,
            showHint: value => { if (turn === latestHint.current) showHint(value); },
          }, fileOpen);
          openLink({ kind: link.kind, target: link.target }, at, target);
        }
      },
      hint: (at) => {
        latestHint.current++;
        showHint(linkHint(at));
      },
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

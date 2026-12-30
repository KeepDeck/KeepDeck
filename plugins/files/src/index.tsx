/**
 * The Files built-in plugin — a dock tab that browses the workspace file tree
 * and previews file contents over the plugin API's `fs` service, plus a
 * file-open handler that routes the host's terminal file links into that
 * preview. `activate` stashes the context (the host-mounted tab tree reads it
 * back through the runtime holder), registers the tab and the settings
 * section, and DERIVES the handler registration from the plugin's own
 * "openFileLinks" setting — registered while on, disposed when off — so the
 * visible toggle and the click behavior are projections of one state and can
 * never disagree.
 */
// The plugin's own stylesheets ride the module graph: Vite injects them in
// dev; the lib build folds both into the bundle's index.css for the host to
// link. markdown.css after styles.css — document typography over chrome.
import "./styles.css";
import "./markdown.css";
import type {
  Disposable,
  FileOpenHandler,
  KeepDeckPlugin,
  PluginFs,
} from "@keepdeck/plugin-api";
import { setRuntime, type FilesPorts } from "./runtime";
import {
  beginProbe,
  invalidateProbes,
  hasOpenRequestConsumer,
  requestOpen,
  takeOpenRequest,
} from "./openRequests";
import { baseName, parentDir } from "./domain/tree";
import { createFilesView } from "./components/FilesTab";
import { FilesOverlay } from "./components/FilesOverlay";

/** The settings key behind "Open terminal file links in KeepDeck". */
export const OPEN_LINKS_KEY = "openFileLinks";

/** The handler the host's file-open chain calls on a terminal link click. */
/** What the peek opener probes with: the parent's listing. */
interface PeekPorts {
  services: { fs: Pick<PluginFs, "readDir" | "previewScope"> };
}

function peekOpener(ctx: PeekPorts): FileOpenHandler {
  return {
    id: "peek",
    label: "KeepDeck file peek",
    async open({ path }) {
      // Previewable = a PLAIN FILE the fs capability can reach. Probe the
      // parent listing: a scope rejection or a missing entry is a DECLINE
      // (the system opener takes it), never an error. Directories and
      // symlinks decline too — the peek reads plain file contents, a symlink
      // may point at a directory or clean out of the fs scope (the backend
      // refuses to follow it there), and the system opener handles both.
      const latest = beginProbe();
      const scope = ctx.services.fs.previewScope?.(path);
      if (scope === null) return false;
      const current = () => latest() && (!scope || scope.current());
      if (!current()) return true;
      const parent = parentDir(path);
      const name = baseName(path);
      if (!parent || !name) return false;
      let entries;
      try {
        entries = await ctx.services.fs.readDir(parent);
      } catch {
        // Consume an obsolete click so the system opener cannot replay it.
        return !current();
      }
      if (!current()) return true;
      const entry = entries.find((e) => e.name === name);
      if (!entry || entry.kind !== "file") return false;

      // A current click with no viewer still needs the system opener.
      if (!hasOpenRequestConsumer()) return false;

      // The resident FilesOverlay consumes this — no dock involvement at
      // all, so a terminal link never rearranges the user's layout.
      requestOpen({ path, scope });
      return true;
    },
  };
}

export async function registerFiles(ctx: FilesPorts): Promise<void> {
  invalidateProbes();
  setRuntime(ctx);
  ctx.ui.registerView({
    id: "files",
    label: "Files",
    detachable: true,
    create: (initial, host) => createFilesView(initial, ctx, host?.onOpenPreview),
  });
  // The viewer is a RESIDENT overlay, not part of the tab: the tree's own
  // opens need it with the dock in any state, and terminal links need it
  // with the dock closed. Registered unconditionally — it renders nothing
  // until a request arrives.
  ctx.ui.registerOverlay({ id: "viewer", Component: FilesOverlay });
  ctx.settings.registerSection({
    label: "Files",
    fields: [
      {
        kind: "boolean",
        key: OPEN_LINKS_KEY,
        label: "Open terminal file links in KeepDeck",
        default: true,
      },
    ],
  });

  // The derived registration: in the host's file-open chain exactly while the
  // toggle is on. `dispose` unregisters via the context's own tracking, so a
  // later deactivation can't double-dispose.
  let opener: Disposable | null = null;
  const apply = (values: Record<string, unknown>) => {
    const on = values[OPEN_LINKS_KEY] !== false;
    if (on && !opener) {
      opener = ctx.openers.register(peekOpener(ctx));
    } else if (!on && opener) {
      invalidateProbes();
      opener.dispose();
      opener = null;
    }
  };
  apply(await ctx.settings.read());
  ctx.settings.onChange(apply);
}

const activate: KeepDeckPlugin["activate"] = (ctx) => registerFiles(ctx);

const deactivate: KeepDeckPlugin["deactivate"] = () => {
  // Drain the one-slot bus: a request parked in this lifetime must never
  // replay into the NEXT activation's overlay as a stale peek.
  invalidateProbes();
  takeOpenRequest();
  setRuntime(null);
};

const plugin: KeepDeckPlugin = { activate, deactivate };

export default plugin;

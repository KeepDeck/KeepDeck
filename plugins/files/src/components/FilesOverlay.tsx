import { useEffect, useLayoutEffect, useRef, useState, useSyncExternalStore } from "react";
import {
  subscribeOpenRequests,
  takeOpenRequest,
  type OpenRequest,
} from "../openRequests";
import { getRuntime } from "../runtime";
import { FileViewer } from "./FileViewer";

const idle = () => () => {};
const unscoped = () => true;

/**
 * The plugin's resident viewer — the SINGLE consumer of open requests from
 * both producers (the terminal-link handler and the tree's open gestures),
 * rendering the one `FileViewer` for either. Registered as a host overlay,
 * so it lives while the plugin is active regardless of any dock state: a
 * terminal link opens the peek without touching a panel, and closing it
 * leaves the layout exactly as it was. Empty until a request arrives.
 */
export function FilesOverlay() {
  const sequence = useRef(0);
  const [request, setRequest] = useState<(OpenRequest & { serial: number }) | null>(null);

  useEffect(() => {
    const consume = () => {
      const next = takeOpenRequest();
      if (next) setRequest({ ...next, serial: ++sequence.current });
    };
    // A request may predate this mount (activation and render are async to
    // the click); the take-based consume is naturally StrictMode-safe — a
    // re-invoked effect finds the slot empty and touches nothing.
    consume();
    return subscribeOpenRequests(consume);
  }, []);

  // The host cannot see a full-window peek by itself — this overlay is
  // "visible" while it renders nothing — so the viewer says when it covers
  // the deck and when it stops: hotkeys pause behind it, and a pane under it
  // is not on screen for a notification. Unsaid on unmount too; the runtime
  // may already be gone on that path, and the host clears a retired
  // plugin's cover on its own.
  const scope = request?.scope;
  const current = useSyncExternalStore(scope?.subscribe ?? idle, scope?.current ?? unscoped);
  useLayoutEffect(() => {
    // A retired preview must not draw again or focus its former tree.
    if (!current) setRequest(previous => previous === request ? null : previous);
  }, [current, request]);
  const covers = current && request !== null;
  useEffect(() => {
    const say = (value: boolean) => {
      try {
        getRuntime().ui.setOverlayCovers("viewer", value);
      } catch {
        // Torn down.
      }
    };
    say(covers);
    return () => {
      if (covers) say(false);
    };
  }, [covers]);

  if (!request || !current) return null;
  return (
    <FileViewer
      scope={scope}
      serial={request.serial}
      path={request.path}
      root={request.root ?? ""}
      onClose={() => {
        setRequest(null);
        request.onClose?.();
      }}
    />
  );
}

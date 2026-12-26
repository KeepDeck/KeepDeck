import { useCallback, useLayoutEffect, useRef, useState } from "react";
import { closeDockWindow, dockWindowId, focusDockPreview, onDockWindowClosed } from "../ipc/dockWindow";
import { log } from "../ipc/log";

interface Opening {
  child: Window;
  id: string | null;
  closed: Set<string>;
  previewFocus?: Promise<boolean>;
}

interface Destination {
  workspace: string;
  registration?: object;
  tab: string;
  bar: HTMLElement;
  body: HTMLElement;
}

function prepare(doc: Document, tab: string, label: string) {
  doc.title = label + " — KeepDeck";
  doc.documentElement.lang = document.documentElement.lang;
  const base = doc.createElement("base");
  base.href = document.baseURI;
  doc.head.append(base);
  for (const style of document.querySelectorAll('style,link[rel="stylesheet"]')) {
    doc.head.append(doc.importNode(style, true));
  }
  const panel = doc.createElement("div");
  panel.className = "dock dock--window";
  const bar = doc.createElement("div");
  bar.className = "dock__bar";
  const body = doc.createElement("div");
  body.className = "dock__body";
  panel.append(bar, body);
  doc.body.append(panel);
  return { tab, bar, body };
}

function destroy(opening: Opening) {
  if (opening.id) {
    void closeDockWindow(opening.id).catch((error: unknown) => {
      log.warn("web:dock", String(error));
      opening.child.close();
    });
  } else {
    opening.child.close();
  }
}

/** Only the first webview owns the app and its terminal surface. A child
 * supplies a document for a single live React subtree, until its owner
 * goes away or the person returns to the panel. */
export function useDockWindow(workspace: string | undefined, preview: boolean) {
  const opening = useRef<Opening | null>(null);
  const [target, setTarget] = useState<Destination | null>(null);
  const [ready, setReady] = useState(false);
  const close = useCallback(() => {
    const current = opening.current;
    opening.current = null;
    setTarget(null);
    if (current) destroy(current);
  }, []);

  useLayoutEffect(() => {
    if (!workspace) return;
    let alive = true;
    const subscription = onDockWindowClosed((id) => {
      const current = opening.current;
      if (!alive || !current) return;
      if (!current.id) current.closed.add(id);
      else if (current.id === id) {
        opening.current = null;
        setTarget(null);
      }
    });
    void subscription.then(() => {
      if (alive) setReady(true);
    }, (error: unknown) => log.warn("web:dock", String(error)));
    return () => {
      alive = false;
      setReady(false);
      close();
      void subscription.then((unlisten) => unlisten(), () => {});
    };
  }, [workspace, close]);

  // Every request matters, even when replacing a file in an open preview.
  // The resident overlay remains in the main window for terminal links too.
  const requestPreview = useCallback(() => {
    const current = opening.current;
    if (!current?.id) return;
    current.previewFocus = focusDockPreview(current.id, true).catch((error: unknown) => {
      log.warn("web:dock", String(error));
      return false;
    });
  }, []);

  useLayoutEffect(() => {
    const current = opening.current;
    const id = current?.id;
    if (preview || !id || !current.previewFocus) return;
    const moved = current.previewFocus;
    delete current.previewFocus;
    void moved.then((fromChild) => {
      if (fromChild && current === opening.current && !current.previewFocus) {
        return focusDockPreview(id, false);
      }
    }).catch((error: unknown) => log.warn("web:dock", String(error)));
  }, [preview]);

  function open(tab: string, label: string, registration?: object) {
    if (!workspace || !ready || opening.current) return;
    const child = window.open("about:blank", "_blank", "popup=yes,width=940,height=680,resizable=yes");
    if (!child) return;
    const current: Opening = { child, id: null, closed: new Set() };
    opening.current = current;
    void dockWindowId().then((id) => {
      if (opening.current !== current) return;
      current.id = id;
      if (!id || current.closed.has(id) || child.closed) {
        close();
        return;
      }
      setTarget({ ...prepare(child.document, tab, label), workspace, registration });
    }).catch((error: unknown) => {
      log.warn("web:dock", String(error));
      if (opening.current === current) close();
    });
  }

  return { target: target?.workspace === workspace ? target : null, requestPreview, open: ready ? open : null, close };
}

export type DockWindow = ReturnType<typeof useDockWindow>;

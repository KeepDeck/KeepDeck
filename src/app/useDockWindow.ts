import { useCallback, useLayoutEffect, useRef, useState } from "react";
import { closeDockWindow, focusDockPreview, onDockWindowEvent } from "../ipc/dockWindow";
import type { PluginManager } from "./pluginManager";
import type { ViewRegistration } from "./pluginViews";
import { log } from "../ipc/log";

interface Address {
  id: string;
  workspace: string;
  registration?: object;
  tab: string;
}

interface Destination extends Address {
  bar: HTMLElement;
  body: HTMLElement;
}

interface Opening extends Address {
  label: string;
  child: Window | null;
  ready: boolean;
  closing: boolean;
  abandoned?: boolean;
  destination?: Destination;
  stopWaiting(): void;
  afterClose?: () => void;
  previewFocus?: Promise<boolean>;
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

function warn(error: unknown) {
  log.warn("web:dock", String(error));
}

/** The main page owns one proxy. WebKit can deliver native events before
 * window.open returns, and the blank document can become usable later still. */
export function useDockWindow(workspace: string | undefined, preview: boolean, onRefused?: (empty: boolean) => void) {
  const opening = useRef<Opening | null>(null);
  const [pending, setPending] = useState<Address | null>(null);
  const [target, setTarget] = useState<Destination | null>(null);
  const [closing, setClosing] = useState(false);
  const [retryClose, setRetryClose] = useState(false);
  const [listening, setListening] = useState(false);
  const report = useRef(onRefused);
  report.current = onRefused;

  const refused = useCallback((current: Opening) => {
    if (opening.current !== current) return;
    current.closing = false;
    setClosing(false);
    delete current.afterClose;
    if (!current.child || current.child.closed) {
      // No live proxy. A failed cancellation cannot hold the button forever.
      opening.current = null;
      setPending(null);
      setTarget(null);
      setRetryClose(false);
      return;
    }
    const empty = !!current.abandoned || !current.destination;
    if (empty) {
      current.abandoned = true;
      setPending(null);
      setTarget(null);
      setRetryClose(true);
    }
    report.current?.(empty);
  }, []);

  const close = useCallback(() => {
    const current = opening.current;
    if (!current || current.closing) return;
    current.closing = true;
    setClosing(true);
    setRetryClose(false);
    current.stopWaiting();
    void closeDockWindow(current.id).catch((error: unknown) => {
      warn(error);
      refused(current);
    });
  }, [refused]);

  const abandon = useCallback(() => {
    const current = opening.current;
    if (!current) return;
    current.abandoned = true;
    setTarget(null);
    setPending(null);
    delete current.afterClose;
    close();
  }, [close]);

  const attach = useCallback((current: Opening) => {
    if (opening.current !== current || !current.ready || !current.child ||
        current.closing || current.abandoned || current.destination) return;
    try {
      if (current.child.closed) return close();
      const doc = current.child.document;
      if (!doc.body || !doc.head) return;
      const { id, workspace, registration, tab, label } = current;
      current.stopWaiting();
      current.destination = { ...prepare(doc, tab, label), id, workspace, registration };
      setPending(null);
      setTarget(current.destination);
    } catch (error) {
      warn(error);
      close();
    }
  }, [close]);

  useLayoutEffect(() => {
    let alive = true;
    const subscription = onDockWindowEvent((event, id) => {
      const current = opening.current;
      if (!alive || !current || current.id !== id) return;
      switch (event) {
        case "ready":
          current.ready = true;
          attach(current);
          break;
        case "closed":
          current.stopWaiting();
          opening.current = null;
          setClosing(false);
          setRetryClose(false);
          setPending(null);
          setTarget(null);
          current.afterClose?.();
          break;
        case "refused":
          refused(current);
          break;
      }
    });
    void subscription.then(() => { if (alive) setListening(true); }, warn);
    return () => {
      alive = false;
      close();
      opening.current = null;
      void subscription.then((stop) => stop(), () => {});
    };
  }, [attach, close, refused]);

  useLayoutEffect(() => {
    const current = opening.current;
    if (current && current.workspace !== workspace) abandon();
  }, [workspace, abandon]);

  // A newer command supersedes the queued destination. A stale Panel button
  // has no such power, even while its own document still exists.
  const route = useCallback((instance: string, registration: object, show: () => void) => {
    const current = opening.current;
    if (!current || current.abandoned || (!current.closing && current.workspace === instance && current.registration === registration)) {
      show();
      return;
    }
    current.afterClose = show;
    close();
  }, [close]);

  const returnToPanel = useCallback((id: string, show: () => void) => {
    const current = opening.current;
    if (!current || current.id !== id || current.closing || current.abandoned) return;
    current.afterClose = show;
    close();
  }, [close]);

  const requestPreview = useCallback(() => {
    const current = opening.current;
    if (!current?.destination || current.closing) return;
    current.previewFocus = focusDockPreview(current.id, true).catch((error: unknown) => {
      warn(error);
      return false;
    });
  }, []);

  useLayoutEffect(() => {
    const current = opening.current;
    if (preview || !current?.previewFocus) return;
    const moved = current.previewFocus;
    delete current.previewFocus;
    void moved.then((fromChild) => {
      if (fromChild && current === opening.current && !current.previewFocus && !current.closing) {
        return focusDockPreview(current.id, false);
      }
    }).catch(warn);
  }, [preview]);

  function open(tab: string, label: string, registration?: object) {
    if (!workspace || !listening || opening.current) return;
    const uuid = crypto.randomUUID();
    const address = { id: `dock-${uuid}`, workspace, registration, tab };
    const current: Opening = {
      ...address, label, child: null, ready: false, closing: false,
      stopWaiting() {},
    };
    opening.current = current;
    setPending(address);
    try {
      const child = window.open(`about:blank?kd=${uuid}`, "_blank", "popup=yes,width=940,height=680,resizable=yes");
      if (opening.current !== current) return;
      if (!child || child.closed) return close();
      current.child = child;
      const loaded = () => attach(current);
      const timeout = window.setTimeout(() => {
        if (opening.current === current && !current.destination) close();
      }, 5000);
      current.stopWaiting = () => {
        window.clearTimeout(timeout);
        try {
          child.removeEventListener("DOMContentLoaded", loaded);
          child.removeEventListener("load", loaded);
        } catch (error) {
          warn(error);
        }
      };
      child.addEventListener("DOMContentLoaded", loaded);
      child.addEventListener("load", loaded);
      attach(current);
    } catch (error) {
      warn(error);
      close();
    }
  }

  return {
    target: target?.workspace === workspace ? target : null,
    pending: pending?.workspace === workspace ? pending : null,
    open: listening && !pending && !target && !closing && !retryClose ? open : null,
    retryClose, abandon,
    close, returnToPanel, route, requestPreview,
  };
}

export type DockWindow = ReturnType<typeof useDockWindow>;

/** Queue only the latest valid destination while a native window closes.
 * Recheck it at confirmation, since the workspace or registration can retire. */
export function useDockRequest(
  plugins: Pick<PluginManager, "canReveal" | "wireDeckUi">,
  { route }: DockWindow,
  active: string | undefined,
  selectWorkspace: (id: string) => void,
) {
  const [request, setRequest] = useState<{ instance: string; registration: ViewRegistration } | null>(null);
  useLayoutEffect(() => plugins.wireDeckUi({
    reveal(workspace, registration) {
      route(workspace.instance, registration, () => {
        if (!plugins.canReveal(workspace, registration)) return;
        setRequest({ instance: workspace.instance, registration });
        if (workspace.instance !== active) selectWorkspace(workspace.id);
      });
    },
  }), [plugins, active, selectWorkspace, route]);
  useLayoutEffect(() => {
    if (request) setRequest(null);
  }, [request]);
  return request?.instance === active ? request?.registration : undefined;
}

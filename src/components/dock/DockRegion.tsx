import { useImperativeHandle, useLayoutEffect, useRef, useState, type Ref } from "react";
import type { DockWindow } from "../../app/useDockWindow";
import { dockHeld, type DockControls, type DockMode } from "../../presentation/dock";
import { FLOATING, overlap } from "../../presentation/terminal/covers";
import type { DockDisplay } from "../../presentation/layering";
import { useEdgeReveal } from "../useEdgeReveal";
import { useDockTabs, type DockViews } from "./useDockTabs";
import { DockPanel } from "./DockPanel";

interface DockRegionProps {
  control: { pinned: boolean; togglePin(): void; focusPane?(): void };
  tools?: Ref<DockControls>;
  blocked: boolean;
  popup?: DockWindow;
  request?: object;
  onDisplay(display: DockDisplay): void;
  tabs: DockViews;
  activeTab: string | null;
  onSelectTab(id: string): void;
}

/** One visit to a workspace. The deck retains its pin and selected view. */
export function DockRegion({
  control, tools, blocked, popup, request, onDisplay, tabs, activeTab, onSelectTab,
}: DockRegionProps) {
  const edge = useRef<HTMLDivElement>(null);
  const [expanded, setExpanded] = useState(false);
  const [visited, setVisited] = useState(false);
  const [editing, setEditing] = useState(false);
  const { pinned, togglePin } = control;
  const target = popup?.target;
  const pending = popup?.pending;
  const [mode, setMode] = useState<DockMode>("normal");
  const held = dockHeld(mode, pinned);
  const { open, dismiss, preview, reveal } = useEdgeReveal(
    edge, held || editing || blocked || !!target || !!pending, ".dock-trigger",
    mode === "manual" && !pinned && !blocked && !target && !pending ? () => setMode("normal") : undefined,
  );
  const dock = useDockTabs(tabs, {
    remembered: activeTab, pinned, mode, expanded, blocked, request, target, pending, preview: open,
  });

  const { display, place, focus, closeWindow, selected } = dock;
  const closePopup = popup?.abandon;
  useLayoutEffect(() => {
    if (closeWindow) closePopup?.();
    if (place === "window" || (pinned && dock.reveal) || (mode === "parked" && open)) setMode("normal");
    if (held || place === "window" || (pinned && dock.reveal)) dismiss();
    else if (dock.reveal) reveal();
  }, [mode, open, held, pinned, place, closeWindow, closePopup, dismiss, dock.reveal, reveal, request]);

  const handled = useRef<object | undefined>(undefined);
  useLayoutEffect(() => {
    if (!request) {
      handled.current = undefined;
      return;
    }
    if (!dock.reveal || !selected || handled.current === request) return;
    handled.current = request;
    if (selected.id !== activeTab) onSelectTab(selected.id);
    if (focus === "window") target?.body.ownerDocument.defaultView?.focus();
    if (focus === "panel") edge.current?.querySelector<HTMLElement>('[aria-selected="true"]')?.focus();
  }, [request, dock.reveal, focus, target, selected, activeTab, onSelectTab]);

  useLayoutEffect(() => {
    onDisplay(display);
    if (display === "hidden") {
      setExpanded(false);
      setEditing(false);
    } else {
      setVisited(true);
    }
  }, [display, onDisplay]);
  useLayoutEffect(() => () => onDisplay("hidden"), [onDisplay]);

  const focusAfter = useRef<"tab" | "pane" | null>(null);
  useLayoutEffect(() => {
    const next = focusAfter.current;
    focusAfter.current = null;
    if (blocked || !next) return;
    if (next === "pane" && !dock.panel) control.focusPane?.();
    if (next === "tab" && dock.panel) edge.current?.querySelector<HTMLElement>('[role="tab"][aria-selected="true"]')?.focus();
  }, [dock.panel, blocked, control]);

  const hide = (reason: "parked" | "hidden") => {
    dismiss();
    setMode(pinned ? reason : "normal");
  };
  const close = () => {
    setMode("normal");
    dismiss();
    if (pinned) togglePin();
  };
  const returnToPanel = () => {
    if (target) popup?.returnToPanel(target.id, () => {
      if (!pinned) reveal();
    });
  };
  const toggle = () => {
    switch (dock.tools) {
      case "return": returnToPanel(); break;
      case "close": close(); break;
      case "pin": togglePin(); break;
      case "restore": setMode("normal"); break;
    }
  };
  const resizing = () => !!edge.current?.querySelector(".dock__resize:active");
  const pin = () => {
    if (!dock.pin || resizing()) return;
    if (!dock.panel) focusAfter.current = "tab";
    setMode("normal");
    if (dock.pin === "restore") return;
    // An unpin returns to hover even when the pointer has already left.
    // Opening from hidden first gives the user a chance to enter.
    if (dock.pin === "open-unpinned") reveal();
    if (dock.pin === "unpin") preview();
    togglePin();
  };
  const shortcut = () => {
    if (resizing()) return;
    switch (dock.shortcut) {
      case "focus": target?.body.ownerDocument.defaultView?.focus(); break;
      case "hide":
        focusAfter.current = "pane";
        hide("hidden");
        break;
      case "show":
        focusAfter.current = "tab";
        setMode(pinned ? "normal" : "manual");
        break;
    }
  };
  const uncover = (paneId: string) => {
    if (!dock.panel) return;
    const body = edge.current?.parentElement;
    const panel = edge.current?.querySelector(FLOATING);
    if (!body || !panel) return;
    const panes = body.querySelectorAll<HTMLElement>(".deck__workspace:not(.deck__workspace--hidden) .pane[data-pane-id]:not(.pane--hidden)");
    const pane = Array.from(panes).find((element) => element.dataset.paneId === paneId);
    if (!pane) return;
    // The animation translates the border box. Test its final position,
    // without the resize target or shadow protruding into the stage.
    const { width, height, y } = panel.getBoundingClientRect();
    const x = body.getBoundingClientRect().right - width;
    if (expanded || overlap(pane.getBoundingClientRect(), { x, y, width, height })) {
      hide(dock.pinShown ? "parked" : "hidden");
    }
  };
  useImperativeHandle(tools, () => ({ toggle, shortcut, pin, uncover }));

  return (
    <div ref={edge} className="dock-region">
      {place === "hidden" && !blocked && (
        <button type="button" className="dock-edge" aria-label="Show tools" onClick={toggle} />
      )}
      {(visited || place !== "hidden") && (
        <DockPanel
          tabs={dock.items}
          popup={closeWindow ? undefined : popup}
          onReturn={returnToPanel}
          activeTab={selected?.id ?? null}
          onSelectTab={id => {
            if (pending && id !== pending.tab) closePopup?.();
            onSelectTab(id);
          }}
          visible={dock.panel}
          expanded={expanded}
          pinned={dock.pinShown}
          onPin={pin}
          onExpand={() => setExpanded(!expanded)}
          onClose={close}
          onEditing={setEditing}
        />
      )}
    </div>
  );
}

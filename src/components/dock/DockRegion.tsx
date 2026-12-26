import { useImperativeHandle, useLayoutEffect, useRef, useState, type Ref } from "react";
import type { DockWindow } from "../../app/useDockWindow";
import type { DockDisplay } from "../../presentation/layering";
import { useEdgeReveal } from "../useEdgeReveal";
import { useDockTabs, type DockViews } from "./useDockTabs";
import { DockPanel } from "./DockPanel";

interface DockRegionProps {
  control: { pinned: boolean; togglePin(): void };
  tools?: Ref<{ toggle(): void }>;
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
  const { open, dismiss, preview, reveal } = useEdgeReveal(
    edge, pinned || editing || blocked || !!target || !!pending, ".dock-trigger",
  );
  const dock = useDockTabs(tabs, {
    remembered: activeTab, pinned, expanded, blocked, request, target, pending, preview: open,
  });

  const { display, place, focus, closeWindow, selected } = dock;
  const closePopup = popup?.abandon;
  useLayoutEffect(() => {
    if (closeWindow) closePopup?.();
    if (pinned || place === "window") dismiss();
    else if (dock.reveal) reveal();
  }, [pinned, place, closeWindow, closePopup, dismiss, dock.reveal, reveal, request]);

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

  const close = () => {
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
    }
  };
  useImperativeHandle(tools, () => ({ toggle }));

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
          onSelectTab={onSelectTab}
          visible={dock.panel}
          expanded={expanded}
          pinned={pinned}
          onPin={() => {
            if (pinned) preview();
            togglePin();
          }}
          onExpand={() => setExpanded(!expanded)}
          onClose={close}
          onEditing={setEditing}
        />
      )}
    </div>
  );
}

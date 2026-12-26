import { useLayoutEffect, useRef, useState } from "react";
import type { DockWindow } from "../../app/useDockWindow";
import type { DockDisplay } from "../../presentation/layering";
import { useEdgeReveal } from "../useEdgeReveal";
import { useDockTabs, type DockViews } from "./useDockTabs";
import { DockPanel } from "./DockPanel";

interface DockRegionProps {
  control: { open: boolean; onToggle(): void };
  blocked: boolean;
  popup?: DockWindow;
  onDisplay(display: DockDisplay): void;
  tabs: DockViews;
  activeTab: string | null;
  onSelectTab(id: string): void;
}

/** The workspace owns the pin and selected plugin. Pointer presence and
 * the expanded size last only for this visit to the workspace. */
export function DockRegion({ control, blocked, popup, onDisplay, tabs, activeTab, onSelectTab }: DockRegionProps) {
  const edge = useRef<HTMLDivElement>(null);
  const [expanded, setExpanded] = useState(false);
  const [visited, setVisited] = useState(false);
  const [editing, setEditing] = useState(false);
  const pinned = control.open;
  const detached = !!popup?.target;
  const reveal = useEdgeReveal(edge, pinned || editing || blocked || detached, ".dock-trigger");
  const { dismiss } = reveal;
  const wasPinned = useRef(pinned);
  useLayoutEffect(() => {
    // The toolbar closes the panel. Only Unpin hands it back to preview.
    if (detached || pinned || (wasPinned.current && !reveal.open)) dismiss();
    wasPinned.current = pinned;
  }, [detached, pinned, reveal.open, dismiss]);

  const visible = !detached && (pinned || reveal.open);
  const mounted = visited || visible;
  const items = useDockTabs(tabs, activeTab, popup?.target?.tab, visible, blocked);
  const display = !visible ? "hidden" : expanded ? "expanded" : "panel";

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
    reveal.dismiss();
    if (pinned) control.onToggle();
  };
  const togglePin = () => {
    if (pinned) reveal.preview();
    control.onToggle();
  };

  return (
    <div ref={edge} className="dock-region">
      {!visible && !blocked && (
        <button type="button" className="dock-edge" aria-label="Show tools" onClick={control.onToggle} />
      )}
      {mounted && (
        <DockPanel
          tabs={items}
          popup={popup}
          onReturn={control.onToggle}
          activeTab={activeTab}
          onSelectTab={onSelectTab}
          visible={visible}
          expanded={expanded}
          pinned={pinned}
          onPin={togglePin}
          onExpand={() => setExpanded(!expanded)}
          onClose={close}
          onEditing={setEditing}
        />
      )}
    </div>
  );
}

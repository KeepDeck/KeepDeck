import { createPortal } from "react-dom";
import type { DockWindow } from "../../app/useDockWindow";
import { useLayoutEffect, useRef, useState, type ReactNode, type KeyboardEvent } from "react";
import { CloseIcon, MaximizeIcon, RestoreIcon } from "@keepdeck/ui-kit/icons";
import { composes } from "@keepdeck/ui-kit/composing";
import { isBehindModalLayer } from "../../ui/inertBackground";
import { dismissLayers } from "@keepdeck/ui-kit/useAwayClose";
import { dropBlocker } from "@keepdeck/ui-kit/dropBlocker";
import { announceMove } from "@keepdeck/ui-kit/useRowWindow";

/** One tab with its already-wired renderer. */
export interface DockTabItem {
  id: string;
  label: string;
  element: ReactNode;
  /** The tab's plugin has a problem (a crashed surface) — the strip shows a
   * red alert badge so the failure is visible before the tab is opened. */
  alert?: boolean;
  registration?: object;
  detachable?: boolean;
}

/** Keep visited renderers mounted across tab switches. The terminal surface
 * cuts the panel floor underneath a visible terminal. */
export function DockPanel({
  tabs,
  activeTab,
  onSelectTab,
  visible,
  pinned,
  expanded,
  onPin,
  onExpand,
  onClose,
  onEditing,
  popup,
  onReturn,
}: {
  tabs: DockTabItem[];
  activeTab: string | null;
  onSelectTab: (id: string) => void;
  visible: boolean;
  pinned: boolean;
  expanded: boolean;
  onPin(): void;
  onExpand(): void;
  onClose(): void;
  onEditing(editing: boolean): void;
  popup?: DockWindow;
  onReturn?(): void;
}) {
  const active = tabs.find((t) => t.id === activeTab);
  const activeId = active?.id;
  const target = popup?.target;

  const panel = useRef<HTMLElement>(null);
  useLayoutEffect(() => {
    const body = visible ? panel.current?.querySelector<HTMLElement>(".dock__body:not([hidden])") : null;
    if (body) return () => dismissLayers(body);
  }, [visible, activeId]);
  const resize = useRef<{ start: number; width: number; pointer: number } | null>(null);
  const setWidth = (width: number) => panel.current?.style.setProperty("--dock-width", Math.max(0, width) + "px");
  // Only toolbar keys belong to the dock. A terminal, plugin or modal keeps
  // its own Escape, including WebKit's keypress after a focus change.
  function keyDown(event: KeyboardEvent) {
    if (event.key !== "Escape" || event.defaultPrevented || event.repeat ||
        event.altKey || event.shiftKey || event.metaKey || event.ctrlKey ||
        composes(event.nativeEvent) || isBehindModalLayer(panel.current)) return;
    event.preventDefault();
    event.stopPropagation();
    if (expanded) onExpand();
    else onClose();
  }

  return (
    <aside
      ref={panel}
      className="dock dock--floating"
      data-expanded={expanded}
      data-open={visible}
      inert={!visible}
      aria-label="Tools"
      {...(visible ? dropBlocker() : {})}
    >
      <div className="dock__floor" aria-hidden />
      <div className="dock__bar" onKeyDown={keyDown}>
        <div className="dock__tabs" role="tablist">
          {tabs.map((tab) => (
            <button
              key={tab.id}
              type="button"
              role="tab"
              aria-selected={tab.id === activeId}
              className={`dock__tab${tab.id === activeId ? " dock__tab--active" : ""}`}
              onClick={() => onSelectTab(tab.id)}
            >
              {tab.label}
              {tab.alert && (
                <span
                  className="dock__tab-alert"
                  role="img"
                  aria-label={`${tab.label} has a problem`}
                >
                  !
                </span>
              )}
            </button>
          ))}
        </div>
        <div className="dock__actions">
          <button type="button" className="dock__pin" aria-pressed={pinned}
            title={pinned ? "Unpin tools · ⇧⌘J" : "Pin tools · ⇧⌘J"} aria-keyshortcuts="Meta+Shift+J"
            onMouseDown={(e) => e.preventDefault()} onClick={onPin}>
            <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor"
              strokeWidth="1.8" strokeLinecap="round" strokeLinejoin="round" aria-hidden>
              <path d="M7 3h10M9 3v6l-4 5h14l-4-5V3M12 14v8" />
            </svg>
            {pinned ? "Pinned" : "Pin"}
          </button>
          <button type="button" aria-expanded={expanded} onClick={onExpand}>
            {expanded ? <RestoreIcon /> : <MaximizeIcon />}
            {expanded ? "Restore" : "Expand"}
          </button>
          {popup?.retryClose && (
            <button type="button" onClick={popup.close}>Close previous window</button>
          )}
          {active?.detachable && popup?.open && (
            <button type="button" onClick={() => popup.open?.(active.id, active.label, active.registration)}>Window</button>
          )}
          <button type="button" aria-label="Close tools" onClick={onClose}><CloseIcon /></button>
        </div>
      </div>
      {tabs.map((tab) => (
        <div
          key={tab.id}
          className="dock__body"
          hidden={tab.id !== activeId}
          inert={tab.id !== activeId}
          role="tabpanel"
          onFocus={(event) => {
            if (event.target.matches("input,textarea,select,iframe,[contenteditable=true]")) onEditing(true);
          }}
          onBlur={() => onEditing(false)}
        >
          {tab.detachable ? (
            <PortableTab destination={target?.tab === tab.id ? target.body : undefined}>
              {tab.element}
            </PortableTab>
          ) : tab.element}
        </div>
      ))}
      {target && createPortal(
        <>
          <span>{active?.label}</span>
          <div className="dock__actions">
            <button type="button" onClick={onReturn}>Panel</button>
          </div>
        </>,
        target.bar,
      )}
      {!expanded && (
        <div
          className="dock__resize"
          role="separator"
          aria-orientation="vertical"
          aria-label="Resize tools"
          title="Drag to resize. Double-click to reset."
          onDoubleClick={() => panel.current?.style.removeProperty("--dock-width")}
          onPointerDown={(event) => {
            if (event.button !== 0 || !panel.current) return;
            event.preventDefault();
            event.currentTarget.setPointerCapture(event.pointerId);
            resize.current = { start: event.clientX, width: panel.current.getBoundingClientRect().width, pointer: event.pointerId };
          }}
          onPointerMove={(event) => {
            const drag = resize.current;
            if (drag?.pointer !== event.pointerId) return;
            setWidth(drag.width + drag.start - event.clientX);
          }}
          onLostPointerCapture={() => { resize.current = null; }}
        />
      )}
    </aside>
  );
}

/** Change documents without changing the portal container. Replacing the
 * container would remount the plugin and lose its current navigation. */
function PortableTab({ destination, children }: { destination?: HTMLElement; children: ReactNode }) {
  const local = useRef<HTMLDivElement>(null);
  const [mount] = useState(() => {
    const node = document.createElement("div");
    node.className = "dock__content";
    return node;
  });
  useLayoutEffect(() => {
    const left = mount.ownerDocument;
    (destination ?? local.current)?.appendChild(mount);
    if (mount.ownerDocument !== left) announceMove(mount);
    return () => {
      dismissLayers(mount);
      mount.remove();
    };
  }, [destination, mount]);
  return (
    <>
      <div className="dock__content" ref={local} />
      {createPortal(children, mount)}
    </>
  );
}

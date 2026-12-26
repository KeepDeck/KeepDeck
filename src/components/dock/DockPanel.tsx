import { createPortal } from "react-dom";
import type { DockWindow } from "../../app/useDockWindow";
import { useLayoutEffect, useRef, useState, type ReactNode, type KeyboardEvent } from "react";
import { CloseIcon, MaximizeIcon, RestoreIcon } from "@keepdeck/ui-kit/icons";
import { composes } from "@keepdeck/ui-kit/composing";
import { isBehindModalLayer } from "../../ui/inertBackground";
import { dropBlocker } from "@keepdeck/ui-kit/dropBlocker";

/** One dock tab as the panel renders it: identity, the strip label, and the
 * already-wired panel content (the composition root decides what props each
 * source of tabs gets — legacy tabs take the deck surface, plugin tabs take
 * snapshots inside an error boundary). */
export interface DockTabItem {
  id: string;
  label: string;
  element: ReactNode;
  /** The tab's plugin has a problem (a crashed surface) — the strip shows a
   * red alert badge so the failure is visible before the tab is opened. */
  alert?: boolean;
  detachable?: boolean;
}

/**
 * The dock: a collapsible tool panel on the right, mirroring the workspaces
 * rail on the left — tabs across the top, one tool per tab. The tab list is
 * OWNED by the caller (legacy built-ins + the plugin registry merged in the
 * composition root); the dock itself only switches. The picked tab is
 * CONTROLLED by the caller — it's remembered per workspace in the deck, so
 * switching workspaces and back returns to the tab that workspace last looked
 * at. Hidden tabs stay MOUNTED, like the settings dialog's sections: the run
 * log's terminal view must not re-mount on every tab switch — a view mounted
 * anew starts over, its scroll and its selection gone.
 *
 * The panel paints its surface on a floor of its own, under the tabs and
 * the bodies, which the terminal surface cuts where a terminal shows in the
 * dock: the panel itself paints nothing over a terminal.
 */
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
  /** The caller's picked tab id. `null` (never chosen) or an id no longer in
   * `tabs` (its plugin was disabled) falls back to the first tab. */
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
  // The picked tab can be absent or disappear — fall back to the first tab
  // instead of rendering an empty dock.
  const active = tabs.find((t) => t.id === activeTab) ?? tabs[0];
  const activeId = active?.id;
  const target = popup?.target;
  const closeWindow = popup?.close;
  useLayoutEffect(() => {
    if (target && (target.tab !== activeId || !active?.detachable)) closeWindow?.();
  }, [target, activeId, active?.detachable, closeWindow]);

  const panel = useRef<HTMLElement>(null);
  const resize = useRef<{ right: number; pointer: number } | null>(null);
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
          {active?.detachable && popup?.open && (
            <button type="button" onClick={() => popup.open?.(active.id, active.label)}>Window</button>
          )}
          <button type="button" aria-label="Close tools" onClick={onClose}><CloseIcon /></button>
        </div>
      </div>
      {tabs.map((tab) => (
        <div
          key={tab.id}
          className="dock__body"
          hidden={tab.id !== activeId}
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
          onPointerDown={(event) => {
            if (event.button !== 0 || !panel.current) return;
            event.preventDefault();
            event.currentTarget.setPointerCapture(event.pointerId);
            resize.current = { right: panel.current.getBoundingClientRect().right, pointer: event.pointerId };
          }}
          onPointerMove={(event) => {
            const drag = resize.current;
            if (drag?.pointer !== event.pointerId) return;
            panel.current?.style.setProperty("--dock-width", Math.max(0, drag.right - event.clientX) + "px");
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
    (destination ?? local.current)?.appendChild(mount);
    return () => mount.remove();
  }, [destination, mount]);
  return (
    <>
      <div className="dock__content" ref={local} />
      {createPortal(children, mount)}
    </>
  );
}

import { type ReactNode } from "react";
import { dropBlocker } from "@keepdeck/ui-kit/dropBlocker";
import type { DockMode } from "../../domain/settings";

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
 *
 * `floating` is the same panel over the deck instead of beside it, and it is a
 * CLASS, not a branch: both geometries render the identical element in the
 * identical place, so switching between them moves nothing in the tree. That
 * is load-bearing — a tab's content may be a plugin's own iframe, and an
 * iframe re-mounted is a document reloaded.
 */
export function DockPanel({
  tabs,
  activeTab,
  onSelectTab,
  mode,
}: {
  tabs: DockTabItem[];
  /** The caller's picked tab id. `null` (never chosen) or an id no longer in
   * `tabs` (its plugin was disabled) falls back to the first tab. */
  activeTab: string | null;
  onSelectTab: (id: string) => void;
  /** The geometry the user picked ([F6]). The setting travels down whole and
   * the mapping to a class lives here — a third geometry then costs one line
   * in this file rather than a new prop shape at every call and test site. */
  mode: DockMode;
}) {
  const floating = mode === "floating";
  // The picked tab can be absent or disappear — fall back to the first tab
  // instead of rendering an empty dock.
  const activeId = tabs.some((t) => t.id === activeTab) ? activeTab : tabs[0]?.id;

  return (
    <aside
      className={`dock${floating ? " dock--floating" : ""}`}
      // Floating, the panel lies over panes, so a file released on it is the
      // panel's business and must not fall through to whatever it covers.
      // Docked it covers nothing, and the marker would be a lie.
      {...(floating ? dropBlocker() : {})}
    >
      <div className="dock__floor" aria-hidden />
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
      {tabs.map((tab) => (
        <div
          key={tab.id}
          className="dock__body"
          hidden={tab.id !== activeId}
          role="tabpanel"
        >
          {tab.element}
        </div>
      ))}
    </aside>
  );
}

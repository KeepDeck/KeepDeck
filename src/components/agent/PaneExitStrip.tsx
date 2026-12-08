/**
 * The strip at the foot of a pane's body once its program has ended — in
 * the body's flow, under the terminal, so the terminal's last output stays in
 * view and can still be scrolled. Maps [`paneExitView`] and emits what a
 * button asks for; decides nothing.
 */
import type { PaneExitAct, PaneExitView } from "../../presentation/paneExitView";

export function PaneExitStrip({ view, onAct }: { view: PaneExitView; onAct(act: PaneExitAct): void }) {
  return (
    <div className="pane__exit" role="status">
      <span className="pane__exit-text">
        <span className="pane__exit-title kd-one-line">{view.title}</span>
        <span className="pane__exit-sub pane__exit-detail kd-one-line">{view.detail}</span>
      </span>
      {view.actions.length > 0 && (
        <div className="pane__exit-actions">
          {/* By place, not by label: a label changes mid-restart, and a
              button remounted under the keyboard would lose its focus. */}
          {view.actions.map((action, place) => (
            <button
              key={place}
              type="button"
              className={`pane__exit-action pane__exit-action--${action.tone}`}
              disabled={action.disabled}
              onClick={() => onAct(action.act)}
            >
              {action.label}
            </button>
          ))}
          {view.alerts.map((alert) => (
            <span key={alert} className="pane__exit-restart-error" role="alert">
              {alert}
            </span>
          ))}
        </div>
      )}
    </div>
  );
}

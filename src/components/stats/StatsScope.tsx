import { Dropdown } from "@keepdeck/ui-kit";
import { scopeWorkspace, type ScopeOptionView, type StatsScopeView } from "../../presentation/stats/statsScopeView";
import type { UsedWorkspace } from "../../ipc/generated/usage/UsedWorkspace";
import { RemoveButton } from "../../ui/RemoveButton";

/** The workspace scope beside the period switcher: the menu its view
 * settles (presentation/stats/statsScopeView.ts), and the way back to
 * every workspace beside it. */
export function StatsScope({ scope, onPick }: { scope: StatsScopeView; onPick(workspace: UsedWorkspace | null): void }) {
  return (
    <div className="stats__scope">
      <Dropdown
        options={scope.options.map((option) => ({ value: option.value, label: <ScopeOption option={option} />, current: option.whole }))}
        value={scope.value}
        onChange={(value) => onPick(scopeWorkspace(scope, value))}
        ariaLabel={scope.label}
        size="sm"
        disabled={scope.idle}
        notes={[{ of: [], words: scope.note }]}
      />
      {scope.clear !== null && <RemoveButton label={scope.clear} onClick={() => onPick(null)} />}
    </div>
  );
}

function ScopeOption({ option }: { option: ScopeOptionView }) {
  return (
    <span className="stats__scope-option">
      <span className="stats__scope-name" title={option.whole}>
        {option.name}
        {option.source !== null && <small>{option.source}</small>}
      </span>
      {option.kind === "used" && (
        <>
          <span className="stats__scope-bar" aria-hidden="true">
            <i style={{ width: `${option.bar * 100}%` }} />
          </span>
          <span className="stats__scope-share">{option.share}</span>
        </>
      )}
      {option.kind === "silent" ? (
        <span className="stats__scope-quiet">{option.note}</span>
      ) : (
        <b className="stats__scope-amount">{option.amount}</b>
      )}
    </span>
  );
}

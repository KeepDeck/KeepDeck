import { GoToIcon } from "@keepdeck/ui-kit";
import { pictureProps } from "@keepdeck/ui-kit/pictureProps";
import { useAgentLifecycle } from "../../app/useAgentLifecycle";
import { usePaneActivity } from "../../app/usePaneActivity";
import { holderDotView, type AgentAt, type HolderDotView } from "../../presentation/tasks";
import { TipButton } from "../../ui/TipButton";

/** What `holder`'s dot shows now. It follows that one pane by itself, so
 * what draws the dot is not built again as the agent goes on. */
function useHolderDot(holder: AgentAt): HolderDotView {
  const paneId = holder.pane.kind === "pane" ? holder.pane.paneId : null;
  return holderDotView(holder, useAgentLifecycle(paneId), usePaneActivity(paneId));
}

/** What a role's agent is doing, as a dot. */
export function HolderDot({ holder }: { holder: AgentAt }) {
  const view = useHolderDot(holder);
  return <span className={view.className} {...pictureProps(view.words)} />;
}

/** The same in words: with a pane to go to, the whole of it is the way there. */
export function HolderLine({ holder, canGo, onGo }: { holder: AgentAt; canGo: boolean; onGo(paneId: string): void }) {
  const { className, state, words, go } = useHolderDot(holder);
  const told = (title?: string) => (
    <span className="tasks__holder-state" title={title}>
      <span className={className} aria-hidden /> {state}
    </span>
  );
  return (
    <span className="tasks__holder-line">
      {go ? (
        // Its tip is the one tip: no title in it.
        <TipButton variant="ghost" size="sm" tip={go.tip} label={go.name} disabled={!canGo} onClick={() => onGo(go.paneId)}>
          {told()}
          <GoToIcon />
        </TipButton>
      ) : (
        told(words)
      )}
    </span>
  );
}

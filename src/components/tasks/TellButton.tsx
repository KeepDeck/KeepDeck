import { useAgentReach } from "../../app/useAgentReach";
import { usePaneActivity } from "../../app/usePaneActivity";
import { useBoardRunner } from "../../app/useRosterAnswers";
import type { TeamSeat } from "../../domain/mail";
import { tellView, type AgentAt, type TellView } from "../../presentation/tasks";
import { TipButton } from "../../ui/TipButton";

export interface TellButtonProps {
  /** The team's seats: who runs its board is asked of them. */
  seats: readonly TeamSeat[];
  agentAt(role: string): AgentAt;
  /** The app asks something over Tasks. */
  held: boolean;
  /** The number is on its way. */
  telling: boolean;
  onTell(role: string, paneId: string): void;
}

/** The way to tell whoever runs the board of the open task; nothing until
 * the role catalog says who does. */
export function TellButton({ seats, ...rest }: TellButtonProps) {
  const runner = useBoardRunner(seats);
  if (runner === undefined) return null;
  return runner === null ? <Tell view={tellView(null, null, undefined, rest.held)} /> : <TellRunner role={runner.address} {...rest} />;
}

function TellRunner({ role, agentAt, held, telling, onTell }: Omit<TellButtonProps, "seats"> & { role: string }) {
  const { pane } = agentAt(role);
  const paneId = pane.kind === "pane" ? pane.paneId : null;
  const view = tellView(role, useAgentReach(paneId), usePaneActivity(paneId), held);
  return <Tell view={view} telling={telling} onTell={paneId === null ? undefined : () => onTell(role, paneId)} />;
}

function Tell({ view, telling = false, onTell = () => {} }: { view: TellView; telling?: boolean; onTell?(): void }) {
  return (
    <TipButton variant="ghost" size="sm" tip={view.tip} label={view.label} disabled={view.refused || telling} onClick={onTell}>
      {view.label}
    </TipButton>
  );
}

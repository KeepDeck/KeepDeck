import { useState, type ReactNode } from "react";
import type { AgreedLinks } from "../../ipc/generated/tasks/AgreedLinks";
import type { LabelMeasure } from "../../ipc/generated/tasks/LabelMeasure";
import type { AgentAt, CardLayer, CardPalette, LinkAs, MadeAs, PaletteKind, ShownLayer, TaskDetailView, Written } from "../../presentation/tasks";
import { ConfirmDialog } from "../../ui/ConfirmDialog";
import { DroppedLinks } from "./DroppedLinks";
import { LabelPickWindow } from "./LabelPickWindow";
import { LinkWindow } from "./LinkWindow";
import { PickWindow } from "./PickWindow";

interface TaskWindowsProps {
  /** The task they are of: the one on screen, or one only found. */
  view: TaskDetailView;
  /** What is open over it, if anything. */
  layer: ShownLayer | null;
  onOpenLayer(taskId: string, layer: CardLayer): void;
  onCloseLayer(): void;
  /** Back to where it was opened, from a window opened in the spotlight;
   * else null. */
  onBack: (() => void) | null;
  /** A label as it is typed, as the board would keep it. */
  measureLabel(text: string): Promise<LabelMeasure>;
  /** Where a role of the task's team works. */
  agentAt(role: string): AgentAt;
  onPick(taskId: string, palette: PaletteKind, value: string, chosen: boolean): Promise<Written>;
  /** Another kind of link chosen in its window. */
  onLinkAs(as: LinkAs): void;
  /** It is linked with the task `to`, or a new one of a title is made and
   * linked, by the uid it takes. */
  onLink(taskId: string, as: LinkAs, to: string | null): void;
  onMakeLinked(taskId: string, as: MadeAs, title: string): { uid: string; written: Promise<Written> };
  onDuplicate(taskId: string): void;
  /** `agreed`: the links its confirm listed, to be dropped with it. */
  onTransfer(taskId: string, teamId: string, agreed: AgreedLinks | null): void;
  transferring: boolean;
  /** The transfer's confirm put away. */
  onDropTransfer(): void;
  /** Why the transfer was refused, drawn in its confirm. */
  transferRefusal?: ReactNode;
}

/** What opens over a task: its picks, the copy's confirm and the
 * transfer's. */
export function TaskWindows({
  view,
  layer,
  onOpenLayer,
  onCloseLayer,
  onBack,
  measureLabel,
  agentAt,
  onPick,
  onLinkAs,
  onLink,
  onMakeLinked,
  onDuplicate,
  onTransfer,
  transferring,
  onDropTransfer,
  transferRefusal,
}: TaskWindowsProps) {
  const step = onBack && { of: view.id, onBack };
  const pickIn = (palette: CardPalette) => (value: string, chosen: boolean) => onPick(view.id, palette, value, chosen);
  return (
    <>
      {layer?.kind === "palette" && layer.palette !== "label" && (
        <PickWindow key={layer.palette} view={view.palette(layer.palette)} onPick={pickIn(layer.palette)} onClose={onCloseLayer} agentAt={agentAt} step={step} />
      )}
      {layer?.kind === "palette" && layer.palette === "label" && (
        <LabelPickWindow
          viewOf={(typed) => view.palette("label", typed)}
          measure={measureLabel}
          onPick={pickIn("label")}
          onClose={onCloseLayer}
          step={step}
        />
      )}
      {layer?.kind === "link" && (
        <LinkWindow
          viewOf={(text, making) => view.linking(layer.as, text, making)}
          onAs={onLinkAs}
          onLink={(as, to) => onLink(view.id, as, to)}
          onMake={(as, title) => onMakeLinked(view.id, as, title)}
          onClose={onCloseLayer}
          onBack={onBack}
        />
      )}
      {layer?.kind === "duplicate" && (
        <ConfirmDialog
          title={view.duplicate.title}
          message={view.duplicate.message}
          confirmLabel={view.duplicate.confirm}
          confirmDisabled={!view.duplicate.ready}
          cancelLabel={view.duplicate.cancel}
          onConfirm={() => onDuplicate(view.id)}
          onCancel={onCloseLayer}
        />
      )}
      {/* Where to first, then what it means there: the house confirm,
          centred over everything. */}
      {layer?.kind === "transfer" && layer.team === null && (
        <PickWindow
          view={view.transfer.pick}
          onPick={(team) => {
            onOpenLayer(view.id, { kind: "transfer", team });
            return Promise.resolve({ ok: true });
          }}
          onClose={onCloseLayer}
          step={step}
        />
      )}
      {layer?.kind === "transfer" && layer.team !== null && (
        <TransferWindow
          key={view.id}
          view={view.transfer}
          team={layer.team}
          transferring={transferring}
          onTransfer={(team, agreed) => onTransfer(view.id, team, agreed)}
          onCancel={onDropTransfer}
          refusal={transferRefusal}
        />
      )}
    </>
  );
}

/** The transfer's confirm. It holds the links there were as it opened, for as
 * long as it is open: one that comes since is new in it. */
function TransferWindow({
  view,
  team,
  transferring,
  onTransfer,
  onCancel,
  refusal,
}: {
  view: TaskDetailView["transfer"];
  team: { value: string; label: string };
  transferring: boolean;
  onTransfer(teamId: string, agreed: AgreedLinks | null): void;
  onCancel(): void;
  refusal: ReactNode;
}) {
  const [opened] = useState(view.links);
  const words = view.confirm(team.label, opened);
  return (
    <ConfirmDialog
      title={words.title}
      message={words.message}
      confirmLabel={words.confirm}
      confirmDisabled={!words.ready || transferring}
      cancelLabel={words.cancel}
      onConfirm={() => onTransfer(team.value, words.agreed)}
      onCancel={onCancel}
    >
      {words.dropped && <DroppedLinks view={words.dropped} />}
      {refusal}
    </ConfirmDialog>
  );
}

import { useState } from "react";
import { PlusIcon } from "@keepdeck/ui-kit";
import { StatusRing } from "@keepdeck/ui-kit/StatusRing";
import { CommandPalette } from "../../ui/CommandPalette";
import { footNote, heldRows, shownRows, type AgentAt, type NotDone, type PaletteRowView, type PaletteView, type Written } from "../../presentation/tasks";
import { rowCount } from "../../presentation/rowSearch";
import { HolderDot } from "./HolderDot";
import { PERSON, notAppliedWords } from "../../presentation/tasks/refusalWords";

export interface PickWindowProps {
  view: PaletteView;
  /** Hears the text as it is typed, for a view that depends on it. */
  onText?(text: string): void;
  /** A row was pressed, `chosen` as it stood; resolves to what became of
   * the change. */
  onPick(value: string, chosen: boolean): Promise<Written>;
  onClose(): void;
  /** Where a role works, for a pick of who does the task. */
  agentAt?(role: string): AgentAt;
  /** For a pick opened from the spotlight: the task it is of, or null, and
   * the way back. */
  step?: { of: string | null; onBack(): void } | null;
  /** The row it is come back to on, until something is typed. */
  startsOn?: string | null;
}

/**
 * A pick open in the palette: the text typed, the rows it was opened with
 * (`heldRows`), and the presses still on their way. The marks are the
 * view's — what the board holds, never what was pressed.
 */
export function PickWindow({ view, onText, onPick, onClose, agentAt, step = null, startsOn = null }: PickWindowProps) {
  const [text, setText] = useState("");
  const [held, setHeld] = useState<PaletteView["sections"] | null>(null);
  const [sent, setSent] = useState<ReadonlySet<string>>(new Set());
  // Why the last press refused was, until the next press; what the view says
  // since, of a text typed meanwhile, is the newer of the two.
  const [refused, setRefused] = useState<NotDone | null>(null);
  const said = view.note ?? null;
  const [heard, setHeard] = useState({ said, newer: false });
  if (heard.said !== said) setHeard({ said, newer: said !== null });
  const rows = held === null ? view.sections : heldRows(held, view.sections);
  // The first rows read are held, and a row that joined them with them.
  if (view.read && (held === null || rowCount(rows) > rowCount(held))) setHeld(rows);

  const pick = (value: string, chosen: boolean) => {
    setSent((before) => new Set(before).add(value));
    setRefused(null);
    void onPick(value, chosen).then((written) => {
      setSent((before) => new Set([...before].filter((other) => other !== value)));
      if (written.ok) return;
      setRefused(written.why);
      setHeard((before) => ({ ...before, newer: false }));
    });
  };

  return (
    <CommandPalette
      label={view.label}
      placeholder={view.placeholder}
      text={text}
      onText={(next) => {
        setText(next);
        onText?.(next);
      }}
      search={view.search ?? text}
      startsOn={text === "" ? startsOn : null}
      waiting={view.of !== undefined && view.of !== text ? "all" : null}
      read={view.read}
      sections={shownRows(rows, view, text).map((section) => ({
        title: section.title,
        items: section.items.map(({ ring, agent, makes, ...row }) => ({
          ...row,
          busy: sent.has(row.value),
          leading: leadingOf({ ring, agent, makes }, agentAt),
        })),
      }))}
      empty={view.empty(text.trim())}
      note={footNote(refused && notAppliedWords(refused, PERSON), said, heard.newer)}
      several={view.several}
      onPick={(row) => pick(row.value, row.chosen ?? false)}
      onClose={onClose}
      step={step && { crumbs: step.of === null ? [view.label] : [step.of, view.label], onBack: step.onBack }}
    />
  );
}

/** What stands before a row: its status, its agent's dot, or the plus of one
 * that makes something. */
function leadingOf({ ring, agent, makes }: Pick<PaletteRowView, "ring" | "agent" | "makes">, agentAt: PickWindowProps["agentAt"]) {
  if (ring) return <StatusRing {...ring} />;
  if (agent !== undefined && agentAt) return agent === null ? <span /> : <HolderDot holder={agentAt(agent)} />;
  return makes && <PlusIcon />;
}

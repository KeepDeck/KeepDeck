import { useState } from "react";
import { PlusIcon } from "@keepdeck/ui-kit";
import { StatusRing } from "@keepdeck/ui-kit/StatusRing";
import { CommandPalette } from "../../ui/CommandPalette";
import { heldRows, rowCount, shownRows, type PaletteView } from "../../presentation/tasks";

export interface PickWindowProps {
  view: PaletteView;
  /** Hears the text as it is typed, for a view that depends on it. */
  onText?(text: string): void;
  /** Why the last write was refused, or null. */
  refusal: string | null;
  /** A row was pressed, `chosen` as it stood; resolves to whether the
   * change was accepted. */
  onPick(value: string, chosen: boolean): Promise<boolean>;
  onClose(): void;
}

/**
 * A pick open in the palette: the text typed, the rows it was opened with
 * (`heldRows`), and the presses still on their way. The marks are the
 * view's — what the board holds, never what was pressed.
 */
export function PickWindow({ view, onText, refusal, onPick, onClose }: PickWindowProps) {
  const [text, setText] = useState("");
  const [held, setHeld] = useState<PaletteView["sections"] | null>(null);
  const [sent, setSent] = useState<ReadonlySet<string>>(new Set());
  // The refusal of a press made here — an older one is not this window's —
  // and its words, kept until the next press: the dialog's line is cleared
  // by the next write that lands, which may be a press made before it.
  const [refused, setRefused] = useState(false);
  const [note, setNote] = useState<string | null>(null);
  if (refused && refusal !== null && refusal !== note) setNote(refusal);
  const rows = held === null ? view.sections : heldRows(held, view.sections);
  // The first rows read are held, and a row that joined them with them.
  if (view.read && (held === null || rowCount(rows) > rowCount(held))) setHeld(rows);

  const pick = (value: string, chosen: boolean) => {
    setSent((before) => new Set(before).add(value));
    setRefused(false);
    setNote(null);
    void onPick(value, chosen).then((landed) => {
      setSent((before) => new Set([...before].filter((other) => other !== value)));
      if (!landed) setRefused(true);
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
      waiting={view.of !== undefined && view.of !== text}
      read={view.read}
      sections={shownRows(rows, view, text).map((section) => ({
        title: section.title,
        items: section.items.map(({ ring, makes, ...row }) => ({
          ...row,
          busy: sent.has(row.value),
          leading: ring ? <StatusRing {...ring} /> : makes && <PlusIcon />,
        })),
      }))}
      empty={view.empty(text.trim())}
      note={note ?? view.note ?? null}
      several={view.several}
      onPick={(row) => pick(row.value, row.chosen ?? false)}
      onClose={onClose}
    />
  );
}

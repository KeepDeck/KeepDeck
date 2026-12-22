import { useState } from "react";
import { StatusRing } from "@keepdeck/ui-kit/StatusRing";
import { CommandPalette } from "../../ui/CommandPalette";
import { heldRows, matching, rowCount, type PaletteView } from "../../presentation/tasks";

interface PickWindowProps {
  view: PaletteView;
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
export function PickWindow({ view, refusal, onPick, onClose }: PickWindowProps) {
  const [text, setText] = useState("");
  const [held, setHeld] = useState<PaletteView["sections"] | null>(null);
  const [sent, setSent] = useState<ReadonlySet<string>>(new Set());
  // The refusal of a press made here: an older one is not this window's.
  const [refused, setRefused] = useState(false);
  const rows = held === null ? view.sections : heldRows(held, view.sections);
  // The first rows read are held, and a row that joined them with them.
  if (view.read && (held === null || rowCount(rows) > rowCount(held))) setHeld(rows);

  const pick = (value: string, chosen: boolean) => {
    setSent((before) => new Set(before).add(value));
    void onPick(value, chosen).then((landed) => {
      setSent((before) => new Set([...before].filter((other) => other !== value)));
      setRefused(!landed);
    });
  };

  return (
    <CommandPalette
      label={view.label}
      placeholder={view.placeholder}
      text={text}
      onText={setText}
      sections={matching(rows, text).map((section) => ({
        title: section.title,
        items: section.items.map(({ ring, ...row }) => ({ ...row, busy: sent.has(row.value), leading: ring && <StatusRing {...ring} /> })),
      }))}
      empty={view.empty(text.trim())}
      note={refused ? refusal : null}
      several={view.several}
      onPick={(row) => pick(row.value, row.chosen ?? false)}
      onClose={onClose}
    />
  );
}

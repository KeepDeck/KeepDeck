import { useLayoutEffect, useState } from "react";
import { PlusIcon } from "@keepdeck/ui-kit";
import { Segmented } from "@keepdeck/ui-kit/Segmented";
import { StatusRing } from "@keepdeck/ui-kit/StatusRing";
import { useOneSend } from "../../app/tasks/useOneSend";
import type { BoardDialog } from "../../app/tasks/useBoardDialog";
import { NOTHING_MADE, makingAnswered, makingSent, textAfterMaking, type LinkAs, type LinkMaking, type LinkPick, type LinkView, type MadeAs, type Written } from "../../presentation/tasks";
import { CommandPalette } from "../../ui/CommandPalette";

export interface LinkWindowProps {
  draft: BoardDialog["linkDraft"];
  /** What is offered for a text, after what was made here. */
  viewOf(text: string, making: LinkMaking): LinkView;
  /** Another kind of link chosen. */
  onAs(as: LinkAs): void;
  /** Linked with the task `to`, or with none: the window is closed by then. */
  onLink(as: LinkAs, to: string | null): void;
  /** A new task of that title, linked so: the uid it takes, and what became
   * of it. */
  onMake(as: MadeAs, title: string): { uid: string; written: Promise<Written> };
  onClose(): void;
  /** Back to the spotlight, from a window opened there; else null. */
  onBack: (() => void) | null;
}

/** The window that links a task with another, open in the palette: the text
 * typed, which another kind of link keeps, and what was made of it. */
export function LinkWindow({ draft, viewOf, onAs, onLink, onMake, onClose, onBack }: LinkWindowProps) {
  const [text, setText] = useState(draft.read);
  useLayoutEffect(() => draft.keep(text), [draft, text]);
  const [making, setMaking] = useState<LinkMaking>(NOTHING_MADE);
  const { send } = useOneSend();
  const view = viewOf(text, making);
  // Once for each task made: its text goes as it is there.
  const [cleared, setCleared] = useState<string | null>(null);
  if (view.done !== null && view.done.uid !== cleared) {
    setCleared(view.done.uid);
    setText(textAfterMaking(text, view.done.title));
  }
  const make = (as: MadeAs, title: string) =>
    void send(async () => {
      const { uid, written } = onMake(as, title);
      setMaking(makingSent({ uid, as, title }));
      const answer = await written;
      setMaking((now) => makingAnswered(now, answer));
    });
  const pick = (asked: LinkPick) => {
    if (asked.kind === "make") make(asked.as, asked.title);
    else onLink(asked.as, asked.to);
  };
  return (
    <CommandPalette
      label={view.label}
      above={
        <>
          {view.heading}
          <Segmented size="sm" takesFocus={false} ariaLabel={view.heading} options={view.kinds} value={view.as} onChange={onAs} />
        </>
      }
      placeholder={view.placeholder}
      text={text}
      onText={setText}
      search={text.trim()}
      waiting={view.pending ? "first" : null}
      read={!view.pending}
      list={view.as}
      rests={view.rests}
      sections={view.sections.map((section) => ({
        title: section.title,
        items: section.items.map(({ ring, makes, ...row }) => ({ ...row, leading: ring ? <StatusRing {...ring} /> : makes && <PlusIcon /> })),
      }))}
      empty={view.empty}
      note={view.note}
      several={false}
      onPick={(row) => pick(row.pick)}
      onClose={onClose}
      step={onBack && { crumbs: [], onBack }}
    />
  );
}

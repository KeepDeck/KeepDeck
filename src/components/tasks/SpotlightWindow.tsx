import { useState } from "react";
import { PlusIcon } from "@keepdeck/ui-kit";
import { StatusRing } from "@keepdeck/ui-kit/StatusRing";
import { useTaskSearch } from "../../app/tasks/useTaskSearch";
import type { BoardAccess } from "../../app/tasks/useBoardDialog";
import { SPOTLIGHT_WORDS, type SpotlightPick, type SpotlightView, type TextAnswer } from "../../presentation/tasks";
import { CommandPalette, type PaletteItem } from "../../ui/CommandPalette";
import { Marked } from "../../ui/Marked";
import { SubtasksBar } from "./SubtasksBar";

interface SpotlightWindowProps {
  /** The boards' doors, and the workspace that is searched. */
  tasks: BoardAccess;
  workspaceId: string;
  /** The board on screen: another one asks the search again. */
  board: unknown;
  /** The text it opens on. */
  opensOn: string;
  /** What is offered for a text, over what the search answered. */
  viewOf(text: string, answer: TextAnswer | null): SpotlightView;
  onPick(pick: SpotlightPick): void;
  onClose(): void;
}

/** The board's spotlight, open: the text typed, and the rows of its view in
 * the palette. */
export function SpotlightWindow({ tasks, workspaceId, board, opensOn, viewOf, onPick, onClose }: SpotlightWindowProps) {
  const [text, setText] = useState(opensOn);
  const view = viewOf(text, useTaskSearch(tasks, workspaceId, text, board));
  const rowOf = (item: PaletteItem) => view.sections.flatMap((section) => section.items).find((row) => row.value === item.value);
  return (
    <CommandPalette
      label={SPOTLIGHT_WORDS.label}
      placeholder={SPOTLIGHT_WORDS.placeholder}
      text={text}
      onText={setText}
      search={text.trim()}
      waiting={view.pending ? "first" : null}
      read={!view.pending}
      sections={view.sections.map((section) => ({
        title: section.title,
        items: section.items.map(({ value, name, key, aside, sure, ring, progress, makes, marked, under, refusal, more }) => ({
          value,
          name,
          key,
          aside,
          sure,
          refusal,
          more: more !== undefined,
          gauge: progress && <SubtasksBar progress={progress} />,
          leading: ring ? <StatusRing {...ring} /> : makes && <PlusIcon />,
          shown: marked && <Marked pieces={marked} />,
          under: under && (
            <>
              <span className="tasks__row-place">{under.place}</span>
              <Marked pieces={under.pieces} />
            </>
          ),
        })),
      }))}
      // There is always something to create.
      empty=""
      note={view.note}
      several={false}
      onPick={(item) => {
        const row = rowOf(item);
        if (row) onPick(row.pick);
      }}
      onMore={(item) => {
        const more = rowOf(item)?.more;
        if (more) onPick(more);
      }}
      onClose={onClose}
    />
  );
}

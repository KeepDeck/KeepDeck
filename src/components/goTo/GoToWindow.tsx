import { useState } from "react";
import { GO_TO_START, lookedInto, steppedBack, typed, type GoToState } from "../../presentation/goTo/goToStep";
import type { GoToPick, GoToPlace, GoToRow, GoToView } from "../../presentation/goTo/goToView";
import { CommandPalette } from "../../ui/CommandPalette";

interface GoToWindowProps {
  /** What is offered where the person is in it. */
  viewOf(state: GoToState): GoToView;
  onGo(place: GoToPlace): void;
  onClose(): void;
}

/** The main window's palette, open: where the person is in it, and the rows
 * of its view. */
export function GoToWindow({ viewOf, onGo, onClose }: GoToWindowProps) {
  const [state, setState] = useState(GO_TO_START);
  const view = viewOf(state);
  const pick = (row: GoToRow, picked: GoToPick) => {
    if (picked.kind === "look") setState((now) => lookedInto(now, picked.step, row.value));
    else onGo(picked);
  };
  return (
    <CommandPalette
      label={view.label}
      placeholder={view.placeholder}
      text={state.text}
      onText={(text) => setState((now) => typed(now, text))}
      search={state.text.trim()}
      list={view.list}
      startsOn={view.startsOn}
      waiting={null}
      read
      sections={view.sections.map(({ title, items }) => ({
        title,
        items: items.map((row) => ({ ...row, leading: <span className={row.dot} aria-hidden />, tabDoes: row.tab?.does })),
      }))}
      empty={view.empty}
      note={null}
      several={false}
      onPick={(row) => pick(row, row.pick)}
      onMore={(row) => row.tab && pick(row, row.tab.pick)}
      onClose={onClose}
      step={view.crumb === null ? null : { crumbs: [view.crumb], onBack: () => setState(steppedBack) }}
    />
  );
}

import { PlusIcon } from "@keepdeck/ui-kit";
import { StatusRing } from "@keepdeck/ui-kit/StatusRing";
import { useWorkspacePalette, type PaletteProps } from "../../app/useWorkspacePalette";
import type { Row } from "../../presentation/palette/rows";
import { words } from "../../presentation/palette/view";
import { CommandPalette } from "../../ui/CommandPalette";
import { Marked } from "../../ui/Marked";
import { useWallClock } from "../../ui/useWallClock";
import { SubtasksBar } from "../tasks/SubtasksBar";
import { TaskGlance } from "../tasks/TaskGlance";

function highlighter(query: string) {
  const words = query.trim().split(/\s+/).filter(Boolean).map((word) => word.replace(/[.*+?^${}()|[\]\\]/g, (character) => "\\" + character));
  const pattern = words.length ? new RegExp("(" + words.join("|") + ")", "iu") : null;
  return (value: string) => {
    if (!pattern || !pattern.test(value)) return value;
    return <Marked pieces={value.split(pattern).map((text, index) => ({ text, hit: index % 2 !== 0 }))} />;
  };
}

function item(row: Row, highlight: ReturnType<typeof highlighter>) {
  return {
    ...row, source: row, stays: true, moreDoes: row.more?.label,
    gauge: row.progress && <SubtasksBar progress={row.progress} />,
    leading: row.dot ? <span className={row.dot} aria-hidden /> : row.ring ? <StatusRing {...row.ring} /> : row.makes && <PlusIcon />,
    shown: row.marked && <Marked pieces={row.marked} />,
    under: row.matchingLabels ? <><span className="tasks__row-place">{words.labels} </span>{highlight(row.matchingLabels)}</> : row.under && <><span className="tasks__row-place">{row.under.place}</span><Marked pieces={row.under.pieces} /></>,
  };
}

/** Both windows mount the same session and hand it their navigation doors. */
export function GoToWindow(props: PaletteProps) {
  const palette = useWorkspacePalette(props, useWallClock(0, true));
  const { frame, view, pending, choose, modes, onBack } = palette;
  const highlight = highlighter(frame.text);
  return (
    <CommandPalette<ReturnType<typeof item>>
      label={frame.mode}
      placeholder={view.placeholder}
      text={frame.text}
      onText={palette.onText}
      search={frame.text.trim()}
      list={frame.mode + "/" + frame.page.kind + "/" + palette.startAt}
      startsOn={frame.row}
      rests={frame.rests}
      waiting={palette.waiting}
      read={!pending}
      highlightText={highlight}
      sections={view.sections.map(({ title, items }) => ({ title, items: items.map((row) => item(row, highlight)) }))}
      empty={view.empty ?? (pending ? "" : words.empty)}
      note={palette.note}
      several={!!view.several}
      modes={{ ...modes, select: (name, row) => modes.select(name, row?.source ?? null), cycle: (direction, row) => modes.cycle(direction, row?.source ?? null) }}
      above={<>
        <span className="palette__scope">⌘K &nbsp; {palette.scope}</span>
        {view.preview && <div className="tasks__glance"><TaskGlance id={view.preview} glances={palette.glances} /></div>}
      </>}
      onPick={(row) => choose(row.pick, row.source)}
      onMore={(row) => { if (row.more) choose(row.more.pick, row.source); }}
      onClose={props.onClose}
      step={onBack ? { crumbs: view.crumbs ?? [], onBack } : null}
    />
  );
}

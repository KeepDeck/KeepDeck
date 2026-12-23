import { useEffect, useMemo, useRef, useState, type KeyboardEvent, type ReactNode } from "react";
import { BY_KEY } from "@keepdeck/ui-kit/focusShown";
import { Button } from "../../ui/Button";
import { BackIcon, ForwardIcon } from "../../ui/icons";
import { useLimitsPeaks } from "../../app/useLimitsPeaks";
import type { UsageReply } from "../../ipc/generated/usage/UsageReply";
import { peaksView, squareStep, weeklyView, type BarsView, type SquareView, type WeeklyView, type WeekShown } from "../../presentation/stats/weeklyView";
import type { DeckWorkspace } from "../../presentation/stats/workspaceNames";
import { NextBadges } from "./NextBadges";

/** Where the keyboard lands on the way back from a day. */
export interface DayLanding {
  date: string;
  withKey: boolean;
}

/** The Weekly tab body: one calendar week as a report, over the core's answer
 * for it, which also says which week that is. What it says is settled in
 * presentation/stats/weeklyView.ts. The limits' readings are not in that
 * answer: their card asks for its own. */
export function Weekly({
  reply,
  deck,
  onSelectWeek,
  onOpenGallery,
  onOpenDay,
  landing,
  onLanded,
}: {
  reply: UsageReply;
  deck: readonly DeckWorkspace[];
  /** Another week, by its Monday's day ordinal; null follows the current
   * one. */
  onSelectWeek(week: number | null): void;
  onOpenGallery(): void;
  /** A press on a day's square, by its date. */
  onOpenDay(date: string, withKey: boolean): void;
  /** The day the reader comes back from: its square takes the focus. */
  landing: DayLanding | null;
  onLanded(): void;
}) {
  const view = useMemo(() => weeklyView(reply, deck), [reply, deck]);
  if (view === null) return null;
  return (
    <div className="stats__weekly">
      <div className="stats__weeknav">
        <Arrow label={view.nav.olderLabel} to={view.nav.older} icon={<BackIcon />} onGo={onSelectWeek} />
        <b>{view.nav.label}</b>
        <Arrow label={view.nav.newerLabel} to={view.nav.newer} icon={<ForwardIcon />} onGo={onSelectWeek} />
      </div>
      <div className="stats__week-top">
        <section className="stats__week-report" aria-label={view.headline.label}>
          <span className="stats__figure-label">{view.headline.label}</span>
          <b className="stats__week-value">{view.headline.value}</b>
          <span className="stats__figure-caption">
            {view.headline.change && (
              <span className={`stats__change stats__change--${view.headline.change.tone}`}>{view.headline.change.text}</span>
            )}
            {view.headline.caption}
          </span>
          <ul className="stats__week-lines">
            {view.lines.map((line) => (
              <li key={line}>{line}</li>
            ))}
          </ul>
        </section>
        <Calendar calendar={view.calendar} onOpenDay={onOpenDay} landing={landing} onLanded={onLanded} />
      </div>
      <div className="stats__glance">
        {view.rhythm.map((group) => (
          <Bars key={group.title} view={group} />
        ))}
        <Peaks week={view.week} />
      </div>
      <div className="stats__glance">
        {view.lists.map((list) => (
          <section key={list.title} className="stats__top" aria-label={list.title}>
            <h3>{list.title}</h3>
            {list.empty !== null && <p className="stats__top-empty">{list.empty}</p>}
            {list.rows.map((row) => (
              <div key={row.key} className={`stats__top-row${row.folded ? " stats__top-row--folded" : ""}`}>
                <span className="stats__top-name">
                  {row.name}
                  {row.source !== null && <small>{row.source}</small>}
                </span>
                <b>
                  <small>{row.share}</small> {row.amount}
                </b>
              </div>
            ))}
          </section>
        ))}
        {view.badges && <NextBadges view={view.badges} onOpenGallery={onOpenGallery} />}
      </div>
    </div>
  );
}

/** The limits' highest readings in the week. */
function Peaks({ week }: { week: WeekShown }) {
  const known = useLimitsPeaks(week.first, week.last);
  const view = useMemo(() => peaksView(known, week), [known, week]);
  return (
    <section className="stats__top" aria-label={view.title}>
      <h3>{view.title}</h3>
      {view.empty !== null && <p className="stats__top-empty">{view.empty}</p>}
      {view.rows.map((row) => (
        <div key={row.key} className="stats__top-row">
          <span className="stats__top-name">
            {row.label}
            {row.since !== null && <small>{row.since}</small>}
          </span>
          <b>{row.pct}</b>
        </div>
      ))}
      {view.later !== null && <p className="stats__top-empty">{view.later}</p>}
    </section>
  );
}

/** The recent weeks, a square a day. The keyboard has one stop among the days
 * that open, on the last one first. */
function Calendar({
  calendar,
  onOpenDay,
  landing,
  onLanded,
}: {
  calendar: WeeklyView["calendar"];
  onOpenDay(date: string, withKey: boolean): void;
  landing: DayLanding | null;
  onLanded(): void;
}) {
  const gridRef = useRef<HTMLDivElement | null>(null);
  const [stop, setStop] = useState<string | null>(landing?.date ?? null);
  const doors = calendar.weeks.flatMap((week) => week.days.filter((day) => day.opens));
  const stopAt = doors.findIndex((day) => day.key === stop);
  const stopKey = doors[stopAt < 0 ? doors.length - 1 : stopAt]?.key;
  useEffect(() => {
    if (landing === null) return;
    gridRef.current?.querySelector<HTMLElement>('button[tabindex="0"]')?.focus(landing.withKey ? BY_KEY : undefined);
    onLanded();
  }, [landing, onLanded]);
  const onKeyDown = (event: KeyboardEvent<HTMLElement>) => {
    if (event.metaKey || event.ctrlKey || event.altKey) return;
    const squares = [...(gridRef.current?.querySelectorAll("button") ?? [])];
    const to = squareStep(event.key, squares.findIndex((square) => square === event.target), squares.length);
    if (to === null) return;
    event.preventDefault();
    squares[to]?.focus(BY_KEY);
  };
  return (
    <section className="stats__heat" aria-label={calendar.title}>
      <h3>
        {calendar.title} <small>{calendar.caption}</small>
      </h3>
      <div ref={gridRef} className="stats__heat-grid" onKeyDown={onKeyDown}>
        {calendar.weeks.map((week) => (
          <div key={week.key} className="stats__heat-week">
            {week.days.map((day) => (
              <Square key={day.key} day={day} stop={day.key === stopKey} onFocus={() => setStop(day.key)} onOpen={(withKey) => onOpenDay(day.key, withKey)} />
            ))}
          </div>
        ))}
      </div>
    </section>
  );
}

function Square({ day, stop, onFocus, onOpen }: { day: SquareView; stop: boolean; onFocus(): void; onOpen(withKey: boolean): void }) {
  const className = `stats__heat-day${day.selected ? " stats__heat-day--selected" : ""}`;
  if (!day.opens) return <i className={`${className} stats__heat-day--off`} data-level={day.level} title={day.title} />;
  return (
    <button
      type="button"
      className={className}
      data-level={day.level}
      title={day.title}
      aria-label={day.title}
      tabIndex={stop ? 0 : -1}
      onFocus={onFocus}
      onClick={(event) => onOpen(event.detail === 0)}
    />
  );
}

function Arrow({
  label,
  to,
  icon,
  onGo,
}: {
  label: string;
  to: { week: number | null } | null;
  icon: ReactNode;
  onGo(week: number | null): void;
}) {
  return (
    <Button size="sm" label={label} disabled={to === null} onClick={() => to !== null && onGo(to.week)}>
      {icon}
    </Button>
  );
}

function Bars({ view }: { view: BarsView }) {
  return (
    <section className="stats__top" aria-label={view.title}>
      <h3>{view.title}</h3>
      {view.empty !== null ? (
        <p className="stats__bars stats__bars--empty">{view.empty}</p>
      ) : (
        <div className={`stats__bars${view.labelled ? "" : " stats__bars--dense"}`}>
          {view.bars.map((bar) => (
            <span key={bar.label} title={bar.title}>
              <i style={{ height: `${bar.height * 100}%` }} />
              {view.labelled && <small>{bar.label}</small>}
            </span>
          ))}
        </div>
      )}
    </section>
  );
}

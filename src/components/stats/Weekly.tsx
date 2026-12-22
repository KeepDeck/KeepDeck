import { useMemo, type ReactNode } from "react";
import { Button } from "../../ui/Button";
import { BackIcon, ForwardIcon } from "../../ui/icons";
import { useLimitsPeaks } from "../../app/useLimitsPeaks";
import type { UsageReply } from "../../ipc/generated/usage/UsageReply";
import { peaksView, weeklyView, type BarsView, type WeeklyView, type WeekShown } from "../../presentation/stats/weeklyView";
import type { DeckWorkspace } from "../../presentation/stats/workspaceNames";
import { NextBadges } from "./NextBadges";

/** The Weekly tab body: one calendar week as a report, over the core's answer
 * for it, which also says which week that is. What it says is settled in
 * presentation/stats/weeklyView.ts. The limits' readings and the badges are
 * not in that answer: each card asks for its own. */
export function Weekly({
  reply,
  deck,
  onSelectWeek,
  onOpenGallery,
}: {
  reply: UsageReply;
  deck: readonly DeckWorkspace[];
  /** Another week, by its Monday's day ordinal; null follows the current
   * one. */
  onSelectWeek(week: number | null): void;
  onOpenGallery(): void;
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
        <Calendar calendar={view.calendar} />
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
        {/* Badge progress is about now: a past week does not show it. */}
        {!view.week.over && <NextBadges onOpenGallery={onOpenGallery} />}
      </div>
      {view.notes.map((note) => (
        <p key={note} className="stats__coverage">{note}</p>
      ))}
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

function Calendar({ calendar }: { calendar: WeeklyView["calendar"] }) {
  return (
    <section className="stats__heat" aria-label={calendar.title}>
      <h3>
        {calendar.title} <small>{calendar.caption}</small>
      </h3>
      <div className="stats__heat-grid">
        {calendar.weeks.map((week) => (
          <div key={week.key} className="stats__heat-week">
            {week.days.map((day) => (
              <i
                key={day.key}
                className={day.selected ? "stats__heat--selected" : undefined}
                data-level={day.level}
                title={day.title}
              />
            ))}
          </div>
        ))}
      </div>
    </section>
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

import { useId, useLayoutEffect, useRef, useState, type KeyboardEvent, type MouseEvent, type ReactNode, type RefObject } from "react";
import { pickerKeyOf } from "@keepdeck/ui-kit/dropdownView";
import { FloatingPanel } from "@keepdeck/ui-kit/FloatingListbox";
import { BY_KEY } from "@keepdeck/ui-kit/focusShown";
import { listStep } from "@keepdeck/ui-kit/listCursor";
import { useAwayClose } from "@keepdeck/ui-kit/useAwayClose";
import type { LocalDayNumber } from "../../presentation/stats/calendar";
import {
  dayPickerView,
  moveDay,
  openDayPicker,
  pointTo,
  pressDay,
  turnTo,
  type DayPicker,
  type DayView,
  type PeriodMenuView,
} from "../../presentation/stats/dayPicker";
import type { DaySpan, StatsPeriod } from "../../presentation/stats/statsPeriods";
import { Button } from "../../ui/Button";
import { BackIcon, ChevronDownIcon, ForwardIcon } from "../../ui/icons";

/** The header's period: one menu of the ready periods, and of the month under
 * them in which days are picked. What it shows and where a key goes is
 * settled in presentation/stats/dayPicker.ts; here are the open calendar and
 * the focus, which is in the panel while it is open. */
export function PeriodMenu({
  menu,
  period,
  days,
  onPick,
  buttonRef,
}: {
  menu: PeriodMenuView;
  period: StatsPeriod;
  /** The days there are to pick from. */
  days: DaySpan;
  onPick(period: StatsPeriod): void;
  buttonRef: RefObject<HTMLButtonElement | null>;
}) {
  const [picker, setPicker] = useState<DayPicker | null>(null);
  // An idle control drops what it had open, as a dropdown does.
  if (menu.idle && picker !== null) setPicker(null);
  const rootRef = useRef<HTMLDivElement | null>(null);
  const panelRef = useRef<HTMLDivElement | null>(null);
  const panelId = useId();
  /** Whether the last act was a key's: a focus it moves shows its ring. */
  const byKeyRef = useRef(false);
  const focusHow = () => (byKeyRef.current ? BY_KEY : undefined);

  useAwayClose(picker !== null, () => setPicker(null), rootRef, panelRef);

  const letGo = () => {
    buttonRef.current?.focus({ ...focusHow(), preventScroll: true });
    setPicker(null);
  };
  // In a low window the panel scrolls, and the day comes into view with the
  // focus.
  const focusCursor = () => stopIn(panelRef.current)?.focus(focusHow());

  // The focus goes with the day it was on: to the next one, into another
  // month, and out of an arrow that has no month left to go to.
  const cursor = picker?.cursor;
  useLayoutEffect(() => {
    const panel = panelRef.current;
    if (cursor === undefined || panel === null) return;
    const active = document.activeElement;
    if (active === null || !panel.contains(active) || active.matches(":disabled, [data-day]")) stopIn(panel)?.focus(focusHow());
  }, [cursor]);

  const onKeyDown = (event: KeyboardEvent<HTMLElement>) => {
    byKeyRef.current = true;
    // Tab walks the panel, and out of it, which closes it.
    if (event.key === "Tab") return;
    const does = pickerKeyOf(event, picker !== null);
    if (does === "pass") return;
    event.stopPropagation();
    if (does === "press") return;
    if (does === "seek" && picker !== null) {
      const at = event.target instanceof HTMLElement ? event.target : null;
      const periods = [...(at?.closest("[data-periods]")?.querySelectorAll("button") ?? [])];
      const step = listStep(event.key, periods.findIndex((item) => item === at), periods.length);
      const moved = at?.matches("[data-day]") ? moveDay(picker, event.key, days) : null;
      if (moved !== null) setPicker(moved);
      else if (periods.length > 0 && step !== null) periods[step]?.focus(BY_KEY);
      else return;
    }
    event.preventDefault();
    if (does === "close") letGo();
  };

  const press = (day: LocalDayNumber) => {
    if (picker === null) return;
    const next = pressDay(picker, day, days);
    onPick(next.period);
    if (next.picker === null) letGo();
    else setPicker(next.picker);
  };

  const view = picker && dayPickerView(picker, period, days);
  return (
    <div
      ref={rootRef}
      className="dropdown dropdown--sm stats__period"
      onKeyDown={onKeyDown}
      onClickCapture={(event) => {
        byKeyRef.current = event.detail === 0;
      }}
    >
      <button
        ref={buttonRef}
        type="button"
        className="form__input dropdown__button"
        aria-label={menu.label}
        title={menu.title}
        aria-haspopup="dialog"
        aria-expanded={picker !== null}
        aria-controls={picker !== null ? panelId : undefined}
        disabled={menu.idle}
        onClick={() => setPicker(picker === null ? openDayPicker(period, days) : null)}
      >
        <span className="dropdown__label">{menu.value}</span>
        <ChevronDownIcon />
      </button>
      {picker && view && (
        <FloatingPanel
          anchorRef={rootRef}
          panelRef={panelRef}
          id={panelId}
          className="stats__days"
          align="end"
          aria-label={view.label}
          onAnchorHidden={letGo}
          onShown={focusCursor}
          tabIndex={-1}
          // A press in the panel leaves the focus where it is: WebKit would
          // take it out, to the dialog, whose Escape closes the statistics. On
          // the panel itself it is its scrollbar's, and the panel takes it.
          onMouseDown={(event: MouseEvent) => {
            if (event.target !== event.currentTarget) event.preventDefault();
          }}
        >
          <div className="stats__days-periods" role="group" aria-label={view.periods.label} data-periods>
            {view.periods.items.map((item) => (
              <button
                key={item.key}
                type="button"
                className={`dropdown__option${item.active ? " dropdown__option--active" : ""}`}
                aria-pressed={item.active}
                onClick={() => {
                  onPick(item.value);
                  letGo();
                }}
              >
                {item.label}
              </button>
            ))}
          </div>
          <div className="stats__days-month">
            <Arrow {...view.older} icon={<BackIcon />} onGo={(day) => setPicker(turnTo(picker, day))} />
            <b aria-live="polite">{view.month}</b>
            <Arrow {...view.newer} icon={<ForwardIcon />} onGo={(day) => setPicker(turnTo(picker, day))} />
          </div>
          <div className="stats__days-grid" role="group" aria-label={view.month}>
            {view.weekdays.map((weekday) => (
              <small key={weekday} aria-hidden="true">
                {weekday}
              </small>
            ))}
            {view.days.map((day, at) =>
              day === null ? (
                <span key={`none-${at}`} />
              ) : (
                <Day
                  key={day.day}
                  day={day}
                  onPress={() => press(day.day)}
                  onOver={() => setPicker((open) => open && pointTo(open, day.day))}
                />
              ),
            )}
          </div>
        </FloatingPanel>
      )}
    </div>
  );
}

function Arrow({ label, to, icon, onGo }: { label: string; to: LocalDayNumber | null; icon: ReactNode; onGo(day: LocalDayNumber): void }) {
  return (
    <Button size="sm" label={label} disabled={to === null} onClick={() => to !== null && onGo(to)}>
      {icon}
    </Button>
  );
}

function Day({ day, onPress, onOver }: { day: DayView; onPress(): void; onOver(): void }) {
  const marks = [day.today && "today", day.picked && "in", day.end && "end"].filter(Boolean);
  return (
    <button
      type="button"
      className={["stats__day", ...marks.map((mark) => `stats__day--${mark}`)].join(" ")}
      data-day
      aria-label={day.label}
      title={day.title}
      aria-pressed={day.picked}
      aria-current={day.today ? "date" : undefined}
      disabled={day.off}
      tabIndex={day.cursor ? 0 : -1}
      onClick={onPress}
      onMouseEnter={onOver}
    >
      {day.text}
    </button>
  );
}

/** The day the keyboard stands on in the month as drawn. */
function stopIn(panel: HTMLElement | null): HTMLElement | null {
  return panel?.querySelector<HTMLElement>('[data-day][tabindex="0"]') ?? null;
}

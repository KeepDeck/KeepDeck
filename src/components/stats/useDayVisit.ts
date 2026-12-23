import { useCallback, useLayoutEffect, useRef, useState, type RefObject } from "react";
import { BY_KEY } from "@keepdeck/ui-kit/focusShown";
import type { StatsView } from "../../app/useStatsView";
import type { StatsTab } from "../../domain/usage/statsTabs";
import { localDayName } from "../../presentation/stats/calendar";
import type { DayLanding } from "./Weekly";

/** Opening a day by a press on it, and the way back: the period and the tab
 * go by the view's owner, and the focus goes along — what was pressed is gone
 * with its tab or its chart. */
export function useDayVisit({ visit, openDay, leaveDay }: StatsView, onSelectTab: (tab: StatsTab) => void, periodRef: RefObject<HTMLButtonElement | null>) {
  const backRef = useRef<HTMLButtonElement | null>(null);
  /** A day was just opened: the way back takes the focus. */
  const [arrival, setArrival] = useState<{ withKey: boolean } | null>(null);
  useLayoutEffect(() => {
    if (arrival !== null) backRef.current?.focus(focusHow(arrival.withKey));
  }, [arrival]);
  /** The day whose square Weekly gives the focus to, once it is drawn. */
  const [landing, setLanding] = useState<DayLanding | null>(null);

  // One function for good: the chart is drawn again for a new one.
  const openBar = useCallback(
    (date: string, withKey: boolean) => {
      openDay(date, "overview");
      setArrival({ withKey });
    },
    [openDay],
  );
  const openSquare = (date: string, withKey: boolean) => {
    openDay(date, "weekly");
    onSelectTab("overview");
    setArrival({ withKey });
  };
  const goBack = (withKey: boolean) => {
    if (visit?.from === "weekly") {
      setLanding({ date: localDayName(visit.day), withKey });
      onSelectTab("weekly");
    } else {
      periodRef.current?.focus(focusHow(withKey));
    }
    leaveDay();
  };
  const landed = useCallback(() => setLanding(null), []);
  return { backRef, landing, landed, openBar, openSquare, goBack };
}

const focusHow = (withKey: boolean) => (withKey ? BY_KEY : undefined);

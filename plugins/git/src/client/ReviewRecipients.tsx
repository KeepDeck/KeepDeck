import { useId, useLayoutEffect, useRef, useState } from "react";
import type { PaneSnapshot, ReviewRecipient, TeamSnapshot } from "@keepdeck/plugin-api";
import { Button, CloseIcon, noAutoCorrect } from "@keepdeck/ui-kit";
import { editNotificationText, notificationTextError, type NotificationText } from "./reviewNotificationMessage";

export type RecipientChoices = ReadonlyMap<string, { label: string; search: string }>;

export function reviewRecipientChoices(seats: readonly ReviewRecipient[], panes: readonly PaneSnapshot[],
  teams?: readonly TeamSnapshot[]): RecipientChoices {
  return reviewRecipientDirectory(panes, teams)(seats);
}

export function reviewRecipientDirectory(panes: readonly PaneSnapshot[], teams?: readonly TeamSnapshot[]) {
  const teamNames = new Map(teams?.map(team => [team.id, team.name]));
  const paneById = new Map(panes.map(pane => [pane.id, pane]));
  return (seats: readonly ReviewRecipient[]): RecipientChoices => {
    const labels = new Map<string, number>();
    const entries = seats.map(({ assignmentUuid, pane: paneId }) => {
      const pane = paneById.get(paneId);
      const team = pane?.team && teamNames.get(pane.team);
      const parts = pane ? [pane.role || pane.name, pane.role && pane.role !== pane.name && pane.name, team || pane.id] : ["Agent", paneId];
      const label = parts.filter(Boolean).join(" · ");
      labels.set(label, (labels.get(label) ?? 0) + 1);
      return { assignmentUuid, label, paneId };
    });
    return new Map(entries.map(({ assignmentUuid, label, paneId }) => {
      const display = (labels.get(label) ?? 0) > 1 ? label + " · " + paneId : label;
      return [assignmentUuid, { label: display, search: display.toLowerCase() }];
    }));
  };
}

export function reviewRecipientLabel(people: RecipientChoices, id: string) {
  return people.get(id)?.label ?? "Agent · " + id.slice(0, 8);
}

export function ReviewRecipients({ people, selected, onToggle, disabled }: {
  people: RecipientChoices;
  selected: ReadonlySet<string>;
  onToggle(id: string): void;
  disabled?: boolean;
}) {
  const [query, setQuery] = useState<string>();
  const input = useRef<HTMLInputElement>(null);
  const find = useRef<HTMLButtonElement>(null);
  const id = useId();
  const lookup = disabled ? undefined : query?.trim().toLowerCase();
  const matches = lookup === undefined ? [] : [...people].filter(([key, person]) =>
    !selected.has(key) && person.search.includes(lookup));

  useLayoutEffect(() => {
    if (query === "") input.current?.focus({ preventScroll: true });
  }, [query]);

  function closeSearch() {
    find.current?.focus({ preventScroll: true });
    setQuery(undefined);
  }

  return <>
    <div className="kdg-review-row">
      {[...selected].map(key => {
        const label = reviewRecipientLabel(people, key);
        return <Button key={key} size="sm" pressed disabled={disabled}
          label={`Remove ${label}`} onClick={() => {
            find.current?.focus({ preventScroll: true });
            onToggle(key);
          }}>
          {label} <CloseIcon />
        </Button>;
      })}
      {!!people.size && <Button size="sm" ref={find} disabled={disabled}
        expanded={lookup !== undefined} controls={lookup === undefined ? undefined : id}
        onClick={() => setQuery(lookup === undefined ? "" : undefined)}>Find people</Button>}
    </div>
    {lookup !== undefined && <div id={id} className="kdg-review-people" onKeyDown={event => {
      if (event.nativeEvent.isComposing || event.key !== "Escape") return;
      event.preventDefault();
      event.stopPropagation();
      closeSearch();
    }}>
      <input {...noAutoCorrect} type="search" ref={input} aria-label="Search people"
        placeholder="Search by name, role or team" value={query} onChange={event => setQuery(event.currentTarget.value)}
        onKeyDown={event => {
          if (event.key !== "Enter" || event.repeat || event.nativeEvent.isComposing || !matches.length) return;
          event.preventDefault();
          onToggle(matches[0][0]);
          closeSearch();
        }} />
      {matches.map(([key, { label }]) => <Button key={key} size="sm" variant="ghost" onClick={() => {
        onToggle(key);
        closeSearch();
      }}>{label}</Button>)}
      {!matches.length && <p>{!lookup && selected.size === people.size ? "Everyone available is selected." : "No matching people."}</p>}
    </div>}
  </>;
}

export function ReviewNoticeText({ message, onChange, readOnly, label = "Add a message (optional)" }: {
  label?: string;
  message: NotificationText;
  onChange?(message: NotificationText): void;
  readOnly?: boolean;
}) {
  const hint = useId();
  const invalid = message.tooLong;
  return <div className="kdg-notice-text">
    <label>
      {label}
      <textarea {...noAutoCorrect} rows={3} value={message.text} readOnly={readOnly}
        aria-invalid={invalid || undefined} aria-describedby={invalid ? hint : undefined}
        onChange={event => onChange?.(editNotificationText(message, event.currentTarget.value))} />
    </label>
    {invalid && <p id={hint} role="alert">{notificationTextError}</p>}
  </div>;
}

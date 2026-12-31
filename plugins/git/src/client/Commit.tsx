import { memo, useLayoutEffect, useMemo, useRef, useState } from "react";
import type { GitGraphRow } from "@keepdeck/plugin-api";
import { FloatingPanel } from "@keepdeck/ui-kit/FloatingListbox";
import { dismissLayers, isEventNode, useAwayClose } from "@keepdeck/ui-kit/useAwayClose";
import { commitTips, tipKind, type CommitTip } from "./commitTips";
import { Lane } from "./Lane";
import type { LaneRow } from "./lanes";
import type { OpenMenu } from "./objectMenu";

const dates = new Intl.DateTimeFormat(undefined, { year: "numeric", month: "short", day: "numeric", hour: "2-digit", minute: "2-digit" });

export function commitDate(seconds: number) {
  const date = new Date(seconds * 1000);
  return Number.isNaN(date.getTime()) ? "Unknown date" : dates.format(date);
}

function TagIcon() {
  return <svg className="kdg-tip-tag" aria-hidden="true" viewBox="0 0 16 16" width="13" height="13"
    fill="none" stroke="currentColor" strokeWidth="1.5" strokeLinejoin="round">
    <path d="M2 2h6l6 6-6 6-6-6Z" /><circle cx="5.25" cy="5.25" r="1" />
  </svg>;
}

type Mode = "hover" | "focus" | "pinned";

export const Commit = memo(function Commit({ row, selected, tabIndex, refs, tips, disabled, line, width, select, onMenu }: {
  onMenu: OpenMenu;
  row: GitGraphRow;
  selected: boolean;
  tabIndex: number;
  refs?: string[];
  tips?: CommitTip[];
  disabled?: boolean;
  line?: LaneRow;
  width: number;
  select(row: GitGraphRow | null): void;
}) {
  const author = row.author + (row.authorTruncated ? "…" : "");
  const subject = (row.subject || "(no subject)") + (row.subjectTruncated ? "…" : "");
  const date = commitDate(row.timestamp);
  const group = useMemo(() => commitTips(tips), [tips]);
  const button = useRef<HTMLButtonElement>(null);
  const badge = useRef<HTMLSpanElement>(null);
  const panel = useRef<HTMLDivElement>(null);
  const leave = useRef<ReturnType<typeof setTimeout> | undefined>(undefined);
  const [mode, setMode] = useState<Mode>();
  const open = !!group && !disabled && !!mode;

  function close() {
    clearTimeout(leave.current);
    setMode(undefined);
  }

  function show(next: Mode) {
    if (!group || disabled || button.current?.closest("[inert]")) return;
    clearTimeout(leave.current);
    if (mode === "pinned") return;
    const list = button.current?.closest<HTMLElement>(".kdg-commits");
    if (list && !mode) {
      if (next === "hover" && list.querySelector('[data-tips="pinned"]')) return;
      dismissLayers(list);
    }
    if (next !== "hover" || !mode) setMode(next);
  }

  function hideHover() {
    if (mode === "hover") leave.current = setTimeout(close, 120);
  }

  useAwayClose(open, close, button, panel);
  useLayoutEffect(() => {
    close();
    return () => clearTimeout(leave.current);
  }, [row, tips, disabled]);
  useLayoutEffect(() => {
    const anchor = button.current;
    const view = anchor?.ownerDocument.defaultView;
    if (!open || !anchor || !view) return;
    function scroll(event: Event) {
      if (!isEventNode(event.target) || !panel.current?.contains(event.target)) close();
    }
    function escape(event: KeyboardEvent) {
      if (event.key !== "Escape" || event.isComposing) return;
      event.preventDefault();
      event.stopPropagation();
      close();
    }
    // A portal lives outside the panel that becomes inert during a switch.
    const observer = new view.MutationObserver(() => {
      if (anchor.closest("[inert]")) close();
    });
    for (let node: HTMLElement | null = anchor; node; node = node.parentElement) {
      observer.observe(node, { attributeFilter: ["inert"] });
    }
    view.addEventListener("scroll", scroll, true);
    view.addEventListener("keydown", escape, true);
    return () => {
      observer.disconnect();
      view.removeEventListener("scroll", scroll, true);
      view.removeEventListener("keydown", escape, true);
    };
  }, [open]);

  return <>
    <button ref={button} type="button" className="kdg-commit" aria-pressed={selected}
      tabIndex={tabIndex} disabled={disabled} data-tips={open ? mode : undefined}
      aria-description={group ? "Right arrow pins references. Page Up and Page Down scroll them. Escape closes." : undefined}
      title={[subject, refs?.join(" · "), author + " · " + date, row.oid].filter(Boolean).join("\n")}
      onFocus={() => show("focus")}
      onContextMenu={event => {
        event.preventDefault();
        event.stopPropagation();
        if (disabled) return;
        event.currentTarget.focus({ preventScroll: true });
        close();
        onMenu({ x: event.clientX, y: event.clientY }, row);
      }}
      onKeyDown={event => {
        if (disabled) return;
        if (group && event.key === "ArrowRight") {
          event.preventDefault();
          show("pinned");
          return;
        }
        if (open && panel.current && (event.key === "PageDown" || event.key === "PageUp")) {
          event.preventDefault();
          panel.current.scrollTop += panel.current.clientHeight * (event.key === "PageDown" ? 1 : -1);
          return;
        }
        if (event.key !== "ContextMenu" && !(event.key === "F10" && event.shiftKey)) return;
        event.preventDefault();
        event.stopPropagation();
        close();
        const rect = event.currentTarget.getBoundingClientRect();
        onMenu({ x: rect.left + 12, y: rect.bottom }, row);
      }}
      onClick={event => {
        if (disabled) return;
        event.currentTarget.focus({ preventScroll: true });
        if (group && isEventNode(event.target) && badge.current?.contains(event.target)) {
          if (mode === "pinned") close();
          else show("pinned");
          return;
        }
        close();
        select(selected ? null : row);
      }}>
      <span className="kdg-lines">{line ? <Lane row={line} width={width} /> : <span aria-hidden="true" />}</span>
      <span className="kdg-message">
        <span ref={badge} className="kdg-refs" data-head={!!group?.primary.current || refs?.[0] === "HEAD"}
          onMouseEnter={() => show("hover")} onMouseLeave={hideHover} title={group ? "" : undefined}>
          {group ? <>
            <span className="kdg-tip-labels">{refs?.join(" · ") ?? group.entries.map(tip => tip.label).join(" · ")}</span>
            {group.hasTag && <TagIcon />}
            <bdi dir="ltr" aria-hidden="true">{group.primary.label}</bdi>
            {group.entries.length > 1 && <span aria-hidden="true">+{group.entries.length - 1}</span>}
          </> : refs?.join(" · ")}
        </span>
        <bdi className="kdg-subject">{subject}</bdi>
      </span>
      <bdi className="kdg-author">{author}</bdi>
      <code>{row.oid.slice(0, 8)}</code>
      <span className="kdg-date">{date}</span>
    </button>
    {open && <FloatingPanel anchorRef={badge} panelRef={panel} className="kdg-tips kd-selectable" aria-label="Commit references"
      onMouseEnter={() => clearTimeout(leave.current)} onMouseLeave={hideHover}>
      <ul>{group.entries.map((tip, index) => <li key={index}>
        <span>{tip.kind === "tag" && <TagIcon />}{tipKind(tip)}</span>
        <bdi dir="ltr">{tip.label}</bdi>
      </li>)}</ul>
    </FloatingPanel>}
  </>;
});

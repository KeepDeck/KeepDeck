import type { ReactNode, Ref } from "react";
import { MaximizeIcon, RestoreIcon } from "./icons";

interface CaptionProps {
  name: string;
  detail: string;
  status?: string;
  title: string;
  expanded: boolean;
  expandLabel: string;
  toggle(): void;
  children: ReactNode;
}

/** The list and the terminal share the existing dock width. The caption
 * can give all its height to the terminal without changing the dock. */
export function TerminalCaption({ name, detail, status, title, expanded, expandLabel, toggle, children }: CaptionProps) {
  return (
    <div className="kd-terminal-caption">
      <span className="kd-terminal-caption__text" title={title}><b>{name}</b> · {detail}</span>
      {status && <span className="kd-terminal-caption__status">· {status}</span>}
      <TerminalAction title={expanded ? "Show list" : expandLabel} onClick={toggle}>
        {expanded ? <RestoreIcon /> : <MaximizeIcon />}
      </TerminalAction>
      {children}
    </div>
  );
}

interface ActionProps {
  ref?: Ref<HTMLButtonElement>;
  title: string;
  label?: string;
  disabled?: boolean;
  onClick(): void;
  children: ReactNode;
}

export function TerminalAction({ ref, title, label, disabled, onClick, children }: ActionProps) {
  return (
    <button ref={ref} className="kd-terminal-caption__action" type="button" title={title} aria-label={label ?? title} disabled={disabled} onClick={onClick}>
      {children}
    </button>
  );
}

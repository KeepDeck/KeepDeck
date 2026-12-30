import { useLayoutEffect, useRef, useState, type ReactNode } from "react";

export function ConfirmPlan<T extends { token: string }>({ plan, disabled, start, label }: {
  plan: T;
  disabled: boolean;
  start(plan: T, click: MouseEvent): void;
  label: string;
}) {
  const consumed = useRef(false);
  return <button type="button" className="kd-btn kd-btn--sm kd-btn--primary" data-git-plan={plan.token}
    disabled={disabled} onClick={event => {
      if (disabled || consumed.current) return;
      consumed.current = true;
      start(plan, event.nativeEvent);
    }}>{label}</button>;
}

/** One visible sheet and one replaceable destination. A selection made
 * during the exit wins without restarting it or mounting a second form. */
export function NavigationForm<T extends object>({ target, children }: {
  target?: T;
  children(target: T, leaving: boolean): ReactNode;
}) {
  const [{ shown, id }, setSheet] = useState({ shown: target, id: 0 });
  const next = useRef(target);
  const sheet = useRef<HTMLDivElement>(null);
  const leaving = !!shown && shown !== target;
  useLayoutEffect(() => {
    next.current = target;
    if (!shown && target) setSheet({ shown: target, id: id + 1 });
  }, [shown, target, id]);
  useLayoutEffect(() => {
    const node = sheet.current;
    if (!leaving || !node) return;
    const showNext = () => setSheet({ shown: next.current, id: id + 1 });
    const owner = node.ownerDocument.defaultView;
    if (!owner || owner.matchMedia("(prefers-reduced-motion: reduce)").matches || !node.animate) {
      showNext();
      return;
    }
    const exit = node.animate([{ transform: "translateX(-100%)" }], {
      duration: 95, easing: "ease-in", fill: "forwards",
    });
    let current = true;
    const finish = () => { if (current) showNext(); };
    void exit.finished.then(finish, finish);
    return () => { current = false; exit.cancel(); };
  }, [leaving, id]);
  if (!shown) return null;
  return (
    <div className="kdg-form-slot">
      <div key={id} className="kdg-form-sheet" ref={sheet} inert={leaving} aria-hidden={leaving || undefined}>
        {children(shown, leaving)}
      </div>
    </div>
  );
}

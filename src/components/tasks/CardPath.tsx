import type { ReactNode } from "react";
import { StatusRing } from "@keepdeck/ui-kit";
import { ChevronDownIcon, ChevronUpIcon } from "@keepdeck/ui-kit/icons";
import { PATH_ROW_KEY, pathLines, type PathStep, type PathView } from "../../presentation/tasks";
import { TipButton } from "../../ui/TipButton";

/** The parents of the open task, each a link to its card, and the steps to
 * the tasks beside it. */
export function CardPath({
  path,
  whole,
  onToggle,
  onFollow,
  onStep,
}: {
  path: PathView;
  whole: boolean;
  onToggle(): void;
  onFollow(taskId: string, pressed: HTMLElement): void;
  onStep(taskId: string): void;
}) {
  return (
    <div className="tasks__path" role="group" aria-label={path.label} data-row={PATH_ROW_KEY}>
      <div className="tasks__path-lines">
        {pathLines(path, whole).map(({ key, className, fold, parent }) => (
          <div key={key} className={className}>
            {fold && (
              <button type="button" className="tasks__path-fold" aria-expanded={fold.open} onClick={onToggle}>
                {fold.words}
              </button>
            )}
            {parent && (
              <button type="button" className={parent.className} data-task={parent.id} onClick={(e) => onFollow(parent.id, e.currentTarget)}>
                <StatusRing {...parent.ring} />
                <code className="tasks__row-id">{parent.id}</code>
                <span className="tasks__path-name">
                  <bdi>{parent.title}</bdi>
                  {parent.count && (
                    <>
                      {" "}
                      <span className="tasks__link-count" title={parent.count.label}>
                        {parent.count.text}
                      </span>
                    </>
                  )}
                </span>
              </button>
            )}
          </div>
        ))}
      </div>
      <span className="tasks__trail">
        <StepButton step={path.previous} onStep={onStep}>
          <ChevronUpIcon />
        </StepButton>
        <StepButton step={path.next} onStep={onStep}>
          <ChevronDownIcon />
        </StepButton>
      </span>
    </div>
  );
}

function StepButton({ step: { tip, to }, onStep, children }: { step: PathStep; onStep(taskId: string): void; children: ReactNode }) {
  return (
    <TipButton size="sm" tip={tip} disabled={to === null} onClick={() => to !== null && onStep(to)}>
      {children}
    </TipButton>
  );
}

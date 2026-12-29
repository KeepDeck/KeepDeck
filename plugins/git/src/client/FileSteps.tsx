import { useImperativeHandle, type RefObject } from "react";
import { Button, ChevronDownIcon, ChevronUpIcon } from "@keepdeck/ui-kit";
import type { FileSource } from "./filePreview";

export interface Steps {
  previous?: () => void;
  next?: () => void;
}

export interface FileNavigation {
  source: FileSource;
  close(): void;
  steps: RefObject<Steps | null>;
}

// The list knows the order of its groups and pages. Route keyboard commands
// through the same two actions as the visible buttons, even from the diff.
export function FileSteps({ navigation, previous, next }: Steps & { navigation: FileNavigation }) {
  useImperativeHandle(navigation.steps, () => ({ previous, next }), [previous, next]);
  return (
    <div className="kdg-file-steps" role="group" aria-label="File navigation">
      <strong>Changed files</strong>
      <Button size="sm" variant="ghost" title="Previous file" disabled={!previous} onClick={() => previous?.()}>
        <ChevronUpIcon />
      </Button>
      <Button size="sm" variant="ghost" title="Next file" disabled={!next} onClick={() => next?.()}>
        <ChevronDownIcon />
      </Button>
    </div>
  );
}

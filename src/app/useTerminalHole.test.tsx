// @vitest-environment happy-dom
import { act, createElement } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it } from "vitest";
import type { SessionId } from "../ipc/generated/lifecycle/SessionId";
import type { HoleForm } from "../ipc/generated/terminal/HoleForm";
import type { TerminalSurface } from "./terminalSurface";
import { NO_CALLS } from "./terminalSurface.test-support";
import { createTerminalRetention } from "./terminalRetention";
import { TerminalRetentionContext } from "./runtimeContext";
import { TerminalSurfaceProvider } from "./terminalSurfaceContext";
import { useTerminalHole } from "./useTerminalHole";

/** An element `session`'s terminal shows through, its hole of `form`. */
function Holed({ session, form }: { session: SessionId; form: HoleForm | null }) {
  const hole = useTerminalHole(session, true, form, NO_CALLS);
  return createElement("div", { ref: hole.ref });
}

/** A surface that keeps, in order, the holes it was handed, the form each
 * was told — by its share of the stage's width — and each let go. */
function recordingSurface() {
  const told: string[] = [];
  const surface: TerminalSurface = {
    hole(_element: HTMLElement, session: SessionId) {
      told.push(`hole ${String(session)}`);
      return {
        search: () => {},
        input: () => {},
        form: (form) => told.push(`${String(session)} ${form === null ? "none" : String(form.widthOf)}`),
        release: () => told.push(`let go ${String(session)}`),
      };
    },
  };
  return { surface, told };
}

const HALF: HoleForm = { widthOf: 0.5, widthPx: -6, heightOf: 1, heightPx: -34 };
const QUARTER: HoleForm = { widthOf: 0.25, widthPx: -9, heightOf: 1, heightPx: -34 };

describe("useTerminalHole", () => {
  let host: HTMLElement;
  let root: Root;

  beforeEach(() => {
    host = document.createElement("div");
    document.body.appendChild(host);
    root = createRoot(host);
  });

  afterEach(() => {
    act(() => root.unmount());
    document.body.innerHTML = "";
  });

  const render = (surface: TerminalSurface, session: SessionId, form: HoleForm | null) =>
    act(() => root.render(createElement(TerminalSurfaceProvider, { surface }, createElement(Holed, { session, form }))));

  it("hands a remounted plugin log the same retention owner across both attachments", () => {
    const owner = createTerminalRetention("workspace", true);
    const owners: unknown[] = [];
    const { surface } = recordingSurface();
    const attach = surface.hole;
    surface.hole = (element, session, calls, retention) => {
      owners.push(retention);
      return attach(element, session, calls, retention);
    };
    const log = createElement(TerminalSurfaceProvider, { surface },
      createElement(TerminalRetentionContext.Provider, { value: owner },
        createElement(Holed, { session: 7, form: null })));
    act(() => root.render(log));
    act(() => root.render(null));
    act(() => root.render(log));
    expect(owners).toEqual([owner, owner]);
    owner.dispose();
  });

  it("tells its hole its form from the start and as it changes, in the same hole, and the hole of another terminal from its start", () => {
    const { surface, told } = recordingSurface();
    render(surface, 7, HALF);
    render(surface, 7, QUARTER);
    render(surface, 8, QUARTER);
    render(surface, 8, null);
    expect(told.filter((each, at) => each !== told[at - 1])).toEqual(["hole 7", "7 0.5", "7 0.25", "let go 7", "hole 8", "8 0.25", "8 none"]);
  });
});

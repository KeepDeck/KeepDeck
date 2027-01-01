// @vitest-environment happy-dom
import { present } from "@keepdeck/plugin-api/testing";
import { act, useState, type ComponentProps } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it } from "vitest";
import { ProjectFoldersField } from "./ProjectFoldersField";

type FieldProps = ComponentProps<typeof ProjectFoldersField>;
type DraftProps = Pick<FieldProps, "pickFolder" | "inspectDir"> & {
  welcomePath: string;
};

function Draft({ welcomePath, ...edges }: DraftProps) {
  const [paths, setPaths] = useState([welcomePath]);
  return <ProjectFoldersField {...edges} paths={paths} onChange={setPaths} />;
}

function deferred<T>() {
  let finish: ((value: T) => void) | undefined;
  const pending = new Promise<T>((resolve) => {
    finish = resolve;
  });
  return { pending, finish: present<(value: T) => void>(finish, "promise resolver") };
}

describe("ProjectFoldersField", () => {
  let host: HTMLElement;
  let root: Root;

  beforeEach(() => {
    host = document.body.appendChild(document.createElement("div"));
    root = createRoot(host);
  });

  afterEach(() => {
    act(() => root.unmount());
    host.remove();
  });

  const render = (props: DraftProps) => act(async () => root.render(<Draft {...props} />));
  const add = () => present(
    Array.from(host.querySelectorAll("button")).find((button) => button.textContent === "Add folder…"),
    "Add folder button",
  );
  const row = (path: string) => present(removeButton(path).closest("li"), `row for ${path}`);
  const visiblePaths = () => Array.from(
    host.querySelectorAll(".project-folders__path"),
    (element) => element.textContent,
  );

  function removeButton(path: string) {
    return present(
      Array.from(host.querySelectorAll("button")).find(
        (button) => button.getAttribute("aria-label") === `Remove ${path}`,
      ),
      `remove button for ${path}`,
    );
  }

  it("preserves the ordered draft through cancel and exact duplicate picks, and lets the user empty it", async () => {
    const welcomePath = "/projects/kernel";
    const plain = "/notes/reference";
    const picks = [plain, null, welcomePath];
    await render({
      welcomePath,
      pickFolder: async () => picks.shift() ?? null,
      inspectDir: async (path) => path === welcomePath
        ? { isRepo: true, branch: "main" }
        : { isRepo: false, branch: null },
    });

    await act(async () => add().click());
    expect(visiblePaths()).toEqual([welcomePath, plain]);
    expect(row(welcomePath).textContent).toContain("main");
    expect(row(plain).textContent).toContain("Folder");

    await act(async () => add().click());
    await act(async () => add().click());
    expect(visiblePaths()).toEqual([welcomePath, plain]);

    act(() => removeButton(welcomePath).click());
    expect(visiblePaths()).toEqual([plain]);
    act(() => removeButton(plain).click());
    expect(visiblePaths()).toEqual([]);
    expect(document.activeElement).toBe(add());
  });

  it("keeps a removed Welcome folder out of the draft when its late Git response arrives", async () => {
    const welcomePath = "/welcome/kernel";
    const otherPath = "/another/kernel";
    type FolderInfo = Awaited<ReturnType<FieldProps["inspectDir"]>>;
    const welcomeProbe = deferred<FolderInfo>();
    const props: DraftProps = {
      welcomePath,
      pickFolder: async () => otherPath,
      inspectDir: async (path) => path === welcomePath
        ? welcomeProbe.pending
        : { isRepo: true, branch: "other-branch" },
    };
    await render(props);
    await act(async () => add().click());
    expect(visiblePaths()).toEqual([welcomePath, otherPath]);

    act(() => removeButton(welcomePath).click());
    await render(props);
    await act(async () => welcomeProbe.finish({ isRepo: true, branch: "old-branch" }));

    expect(visiblePaths()).toEqual([otherPath]);
    expect(row(otherPath).textContent).toContain("other-branch");
    expect(row(otherPath).textContent).not.toContain("old-branch");
  });

  it("appends the picker result to the current draft after a removal during selection", async () => {
    const welcomePath = "/projects/kernel";
    const selected = "/notes";
    const picking = deferred<string>();
    await render({
      welcomePath,
      pickFolder: () => picking.pending,
      inspectDir: async () => ({ isRepo: false, branch: null }),
    });

    act(() => add().click());
    act(() => removeButton(welcomePath).click());
    await act(async () => picking.finish(selected));

    expect(visiblePaths()).toEqual([selected]);
  });
});

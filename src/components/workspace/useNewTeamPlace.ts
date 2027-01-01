/**
 * The reads behind the place a team is given. What they mean and which of them
 * still count is [`placeView`]'s.
 */
import { useEffect, useRef, useState } from "react";
import type { ProjectFolder, RepoCheckout } from "../../domain/deck";
import type { Place } from "../../domain/lifecycle";
import type { Location } from "../../ipc/generated/lifecycle/Location";
import {
  openPlace,
  PLACE_WORDS,
  placeView,
  selectFolder,
  type FolderFacts,
  type FolderHolders,
  type PickedTree,
  type PlaceCheck,
  type PlaceDraft,
  type PlaceKind,
  type PlaceStart,
  type PlaceView,
} from "../../presentation/newTeamPlace";

export interface PlaceReads {
  inspect(path: string): Promise<{ isRepo: boolean; branch: string | null }>;
  /** The repository's worktrees besides its main checkout. */
  trees(path: string): Promise<RepoCheckout[]>;
  branches(path: string): Promise<string[]>;
  holders(path: string): Promise<FolderHolders>;
  /** A free place in the folder's repository, or the word on `candidate`. */
  place(folderId: string, candidate: Place | null): Promise<Location>;
}

export interface NewTeamPlaceDeps {
  folders: readonly ProjectFolder[];
  start?: PlaceStart;
  reads: PlaceReads;
  /** Grows when the request was refused: what was read is read again. */
  revision: number;
  /** Set for a standing team, with the directory it has now. */
  moving: { from: string | null } | null;
  pickFolder(title: string): Promise<string | null>;
}

export interface NewTeamPlace {
  view: PlaceView;
  selectFolder(id: string): void;
  setKind(kind: PlaceKind): void;
  pickTree(tree: PickedTree): void;
  setPath(path: string): void;
  setBranch(branch: string): void;
  setBase(base: string): void;
  choosePath(): Promise<void>;
}

const UNREAD: FolderHolders = { words: null, available: true };

export function useNewTeamPlace({ folders, start, reads, revision, moving, pickFolder }: NewTeamPlaceDeps): NewTeamPlace {
  const [draft, setDraft] = useState<PlaceDraft>(() => openPlace(folders, start));
  const [facts, setFacts] = useState<FolderFacts | null>(null);
  const [check, setCheck] = useState<PlaceCheck | null>(null);
  const deps = useRef({ folders, reads });
  deps.current = { folders, reads };
  const { selection, folderId } = draft;

  useEffect(() => {
    const folder = deps.current.folders.find(({ id }) => id === folderId);
    if (!folder) return;
    const { reads } = deps.current;
    let current = true;
    const learn = (fact: Partial<FolderFacts>) => {
      if (current) setFacts((known) => ({ ...known, ...fact, selection }));
    };
    setCheck(null);
    // A source given before a refusal may be what was refused.
    setFacts((known) => (known?.selection === selection ? { ...known, offer: undefined } : { selection }));
    void (async () => {
      const repo = await reads.inspect(folder.path).catch(() => null);
      learn({ repo });
      if (!current || !repo) return;
      const holdersOf = (path: string) => reads.holders(path).catch(() => UNREAD);
      void holdersOf(folder.path).then((holders) => learn({ holders }));
      if (!repo.isRepo) return;
      void reads.branches(folder.path).then((branches) => learn({ branches }), () => learn({ branches: null }));
      void reads.place(folder.id, null).then((offer) => learn({ offer }), () => learn({ offer: null }));
      void reads.trees(folder.path)
        .then((rows) => Promise.all(rows.map(async (checkout) => ({ checkout, holders: await holdersOf(checkout.path) }))))
        .then((trees) => learn({ trees }), () => learn({ trees: null }));
    })();
    return () => {
      current = false;
    };
  }, [selection, folderId, revision]);

  const view = placeView(folders, draft, facts, check, moving);
  const path = view.tree?.ask?.path ?? null;
  const branch = view.tree?.ask?.branch ?? null;
  useEffect(() => {
    if (folderId === null || path === null || branch === null) return;
    let current = true;
    const timer = setTimeout(() => {
      const told = (answer: Location | null) => {
        if (current) setCheck({ selection, path, branch, answer });
      };
      deps.current.reads.place(folderId, { path, branch }).then(told, () => told(null));
    }, 250);
    return () => {
      current = false;
      clearTimeout(timer);
    };
  }, [selection, folderId, path, branch]);

  const edit = (change: Partial<PlaceDraft>) => setDraft((draft) => ({ ...draft, ...change }));
  return {
    view,
    selectFolder: (id) => setDraft((draft) => selectFolder(draft, id)),
    setKind: (kind) => edit({ kind }),
    pickTree: (tree) => edit({ tree }),
    // Back on the suggestion, a field follows it again.
    setPath: (path) => edit({ path: view.tree?.suggestedPath && path === view.tree.suggestedPath ? null : path }),
    setBranch: (branch) => edit({ branch: view.tree?.suggestedBranch && branch === view.tree.suggestedBranch ? null : branch }),
    setBase: (base) => edit({ base }),
    async choosePath() {
      const path = await pickFolder(PLACE_WORDS.chooseTitle);
      if (path !== null) setDraft((draft) => (draft.selection === selection ? { ...draft, path } : draft));
    },
  };
}

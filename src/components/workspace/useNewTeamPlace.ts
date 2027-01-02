/**
 * The reads behind the place a team is given. What they mean and which of them
 * still count is [`placeView`]'s.
 */
import { useEffect, useRef, useState } from "react";
import type { ProjectFolder, RepoCheckout } from "../../domain/deck";
import type { Place } from "../../domain/lifecycle";
import type { Location } from "../../ipc/generated/lifecycle/Location";
import type { TeamTargetPreview } from "../../ipc/generated/lifecycle/TeamTargetPreview";
import {
  dropTree,
  forgetFolder,
  openPlace,
  PLACE_WORDS,
  placeView,
  selectRepository,
  startTree,
  type ChosenCheck,
  type FolderFacts,
  type FolderHolders,
  type MovingFrom,
  type Picked,
  type PlaceCheck,
  type PlaceDraft,
  type PlaceStart,
  type PlaceView,
  type SourceFacts,
  type TreeDraft,
} from "../../presentation/newTeamPlace";

export interface PlaceReads {
  inspect(path: string): Promise<{ isRepo: boolean; branch: string | null }>;
  /** The repository's worktrees besides its main checkout. */
  trees(path: string): Promise<RepoCheckout[]>;
  branches(path: string): Promise<string[]>;
  holders(path: string): Promise<FolderHolders>;
  /** A free place in the folder's repository, or the word on `candidate`. */
  place(folderId: string, candidate: Place | null): Promise<Location>;
  /** The word on a folder from the system's dialog. Nothing is saved. */
  directory(path: string): Promise<TeamTargetPreview>;
}

export interface NewTeamPlaceDeps {
  /** The project's folders as they are now. */
  folders: readonly ProjectFolder[];
  start?: PlaceStart;
  reads: PlaceReads;
  /** Grows when the request was refused: what was read is read again. */
  revision: number;
  /** The refused request may still have made its worktree. */
  unsure: boolean;
  /** The request is out: what is shown is what was sent. */
  sending: boolean;
  /** Set for a standing team, with the directory it has now. */
  moving: MovingFrom | null;
  pickFolder(title: string): Promise<string | null>;
}

export interface NewTeamPlace {
  view: PlaceView;
  pick(picked: Picked): void;
  chooseFolder(): Promise<void>;
  createTree(): void;
  selectRepository(id: string): void;
  setPath(path: string): void;
  setBranch(branch: string): void;
  setBase(base: string): void;
  choosePath(): Promise<void>;
  /** The folder left the project from this form. */
  forget(folderId: string): void;
}

const UNREAD: FolderHolders = { words: null, available: true };
const NOT_CHECKED: TeamTargetPreview = { kind: "usageUnknown", users: [] };

export function useNewTeamPlace({ folders, start, reads, revision, unsure, sending, moving, pickFolder }: NewTeamPlaceDeps): NewTeamPlace {
  const [draft, setDraft] = useState<PlaceDraft>(() => openPlace(folders, start, moving !== null));
  const [known, setKnown] = useState<ReadonlyMap<string, FolderFacts>>(() => new Map());
  const [source, setSource] = useState<SourceFacts | null>(null);
  const [check, setCheck] = useState<PlaceCheck | null>(null);
  const [chosen, setChosen] = useState<ChosenCheck | null>(null);
  const asks = useRef(0);
  const deps = useRef({ folders, reads, sending });
  deps.current = { folders, reads, sending };
  const { picked, making } = draft;

  useEffect(() => {
    if (unsure) setDraft(dropTree);
  }, [unsure, revision]);

  const listed = JSON.stringify(folders.map(({ id, path }) => [id, path]));
  useEffect(() => {
    const { folders, reads } = deps.current;
    let current = true;
    const holdersOf = (path: string) => reads.holders(path).catch(() => UNREAD);
    for (const { id, path } of folders) {
      const learn = (fact: Partial<FolderFacts>) => {
        if (!current) return;
        setKnown((known) => {
          const before = known.get(id);
          return new Map(known).set(id, { ...(before?.path === path && before), ...fact, path });
        });
      };
      // Its path is known before anything is read of it.
      learn({});
      void (async () => {
        const repo = await reads.inspect(path).catch(() => null);
        learn({ repo });
        if (!current || !repo) return;
        void holdersOf(path).then((holders) => learn({ holders }));
        if (!repo.isRepo) return;
        void reads.trees(path)
          .then((rows) => Promise.all(rows.map(async (checkout) => ({ checkout, holders: await holdersOf(checkout.path) }))))
          .then((trees) => learn({ trees }), () => learn({ trees: null }));
      })();
    }
    return () => {
      current = false;
    };
  }, [listed, revision]);

  const view = placeView(folders, draft, { folders: known, source, check, chosen }, moving, sending);

  // The repository of the new worktree, while one is being filled in.
  const { selection } = making;
  const { repositoryId } = view;
  const repositoryPath = view.repositories.find(({ id }) => id === repositoryId)?.path ?? null;
  useEffect(() => {
    if (repositoryId === null || repositoryPath === null) return;
    const { reads } = deps.current;
    let current = true;
    const learn = (fact: Partial<SourceFacts>) => {
      if (current) setSource((known) => ({ ...(known?.selection === selection && known), ...fact, selection }));
    };
    setCheck(null);
    // A source given before a refusal may be what was refused.
    learn({ offer: undefined });
    void reads.branches(repositoryPath).then((branches) => learn({ branches }), () => learn({ branches: null }));
    void reads.place(repositoryId, null).then((offer) => learn({ offer }), () => learn({ offer: null }));
    return () => {
      current = false;
    };
  }, [selection, repositoryId, repositoryPath, revision]);

  const path = view.tree?.ask?.path ?? null;
  const branch = view.tree?.ask?.branch ?? null;
  useEffect(() => {
    if (repositoryId === null || path === null || branch === null) return;
    let current = true;
    const timer = setTimeout(() => {
      const told = (answer: Location | null) => {
        if (current) setCheck({ selection, path, branch, answer });
      };
      deps.current.reads.place(repositoryId, { path, branch }).then(told, () => told(null));
    }, 250);
    return () => {
      current = false;
      clearTimeout(timer);
    };
  }, [selection, repositoryId, path, branch]);

  const ask = picked?.kind === "chosen" ? picked.ask : null;
  const directory = picked?.kind === "chosen" ? picked.path : null;
  useEffect(() => {
    if (ask === null || directory === null) return;
    let current = true;
    const told = (answer: TeamTargetPreview) => {
      if (current) setChosen({ ask, path: directory, answer });
    };
    // Read again, an answer is dropped. An earlier choice's stays to be shown.
    setChosen((last) => (last?.ask === ask ? null : last));
    deps.current.reads.directory(directory).then(told, () => told(NOT_CHECKED));
    return () => {
      current = false;
    };
  }, [ask, directory, revision]);

  const edit = (change: Partial<TreeDraft>) => setDraft((draft) => ({ ...draft, making: { ...draft.making, ...change } }));
  return {
    view,
    pick: (picked) => setDraft((draft) => ({ ...draft, picked })),
    async chooseFolder() {
      const path = await pickFolder(PLACE_WORDS.chooseFolderTitle);
      if (path === null || deps.current.sending) return;
      const ask = ++asks.current;
      setDraft((draft) => ({ ...draft, picked: { kind: "chosen", path, ask } }));
    },
    createTree: () => setDraft((draft) => startTree(draft, view.pickedIn, folders)),
    selectRepository: (id) => setDraft((draft) => selectRepository(draft, id)),
    // Back on the suggestion, a field follows it again.
    setPath: (path) => edit({ path: view.tree?.suggestedPath && path === view.tree.suggestedPath ? null : path }),
    setBranch: (branch) => edit({ branch: view.tree?.suggestedBranch && branch === view.tree.suggestedBranch ? null : branch }),
    setBase: (base) => edit({ base }),
    forget: (folderId) => {
      // The project may have dropped the folder already: its rows are told by
      // what was read of it.
      const facts = known.get(folderId);
      const rows = facts ? [facts.path, ...(facts.trees ?? []).map(({ checkout }) => checkout.path)] : [];
      setDraft((draft) => forgetFolder(draft, folderId, view.pickedIn, rows));
    },
    async choosePath() {
      const path = await pickFolder(PLACE_WORDS.chooseTitle);
      if (path === null || deps.current.sending) return;
      setDraft((draft) => (draft.making.selection === selection ? { ...draft, making: { ...draft.making, path } } : draft));
    },
  };
}

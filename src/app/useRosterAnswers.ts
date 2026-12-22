import { useEffect, useMemo, useRef, useState } from "react";
import { log } from "../ipc/log";
import type { Admission } from "../ipc/generated/roles/Admission";
import type { Judged } from "../ipc/generated/roles/Judged";
import type { Seat } from "../ipc/generated/roles/Seat";
import { rosterDoors } from "../ipc/roles";
import { roleChoiceReading, roleChoiceView, type RoleChoice } from "../presentation/roleChoiceView";
import { errorMessage } from "@keepdeck/plugin-api";
import { useRoleCatalog } from "./useRoleCatalog";

/**
 * The role catalog's answers about teams, for views that draw them: asked
 * through the role doors with a team's seats as they stand, again
 * whenever those or the catalog change. An answer is shown only while it
 * names the catalog the page holds — one reached against a newer catalog
 * could name a role the page has no label for yet — and until then a view
 * says it is still reading. A view's act is judged again where it lands.
 *
 * `questions` are keyed by what they ask, so a key that stays asks once.
 */
function useJudged<Q, T>(questions: ReadonlyMap<string, Q>, ask: (question: Q) => Promise<Judged<T>>): ReadonlyMap<string, T> {
  const catalog = useRoleCatalog()?.fingerprint ?? null;
  const [answers, setAnswers] = useState<ReadonlyMap<string, Judged<T>>>(() => new Map());
  const latest = useRef({ questions, ask });
  latest.current = { questions, ask };
  // One string for the effect to compare: a key is a question's JSON, which
  // holds no line break.
  const asked = [...questions.keys()].join("\n");
  useEffect(() => {
    if (catalog === null) return;
    let live = true;
    for (const [key, question] of latest.current.questions) {
      latest.current.ask(question).then(
        (judged) => {
          if (live) setAnswers((held) => new Map(held).set(key, judged));
        },
        (e: unknown) => log.warn("web:roles", `a team's roles could not be asked: ${errorMessage(e)}`),
      );
    }
    return () => {
      live = false;
    };
  }, [asked, catalog]);
  return useMemo(() => {
    const shown = new Map<string, T>();
    for (const key of asked === "" ? [] : asked.split("\n")) {
      const judged = answers.get(key);
      if (judged && judged.catalog === catalog) shown.set(key, judged.verdict);
    }
    return shown;
  }, [answers, asked, catalog]);
}

/** The role picker for a team holding `held`: a fact of the catalog when
 * the team holds nobody, else the catalog's answer — reading until it is
 * in. */
export function useRoleChoice(held: readonly Seat[]): RoleChoice {
  const catalog = useRoleCatalog();
  const key = held.length > 0 ? JSON.stringify(held) : null;
  const questions = new Map(key === null ? [] : [[key, held]]);
  const open = useJudged(questions, (team: readonly Seat[]) => rosterDoors.open(team));
  return useMemo(() => {
    if (!catalog) return roleChoiceReading();
    if (key === null) return roleChoiceView(catalog.openToNew, catalog.roles);
    const answer = open.get(key);
    return answer ? roleChoiceView(answer, catalog.roles) : roleChoiceReading();
  }, [catalog, key, open]);
}

/** Whoever of a team holding `held` runs its board and is spoken to: null
 * with nobody, undefined until the catalog answers. */
export function useBoardRunner(held: readonly Seat[]): Seat | null | undefined {
  const key = JSON.stringify(held);
  const runners = useJudged(new Map([[key, held]]), (team: readonly Seat[]) => rosterDoors.boardRunners(team)).get(key);
  return runners && (runners[0] ?? null);
}

/** A move asked of the catalog: onto a team holding `held`, carrying
 * `seat`. */
export interface CarryAsk {
  held: readonly Seat[];
  seat: Seat;
}

/** The catalog's answer to each carry in `asks`, by their key — none for
 * one not answered yet against the catalog the page holds. */
export function useCarried(asks: ReadonlyMap<string, CarryAsk>): ReadonlyMap<string, Admission> {
  const keyOf = (ask: CarryAsk) => JSON.stringify([ask.held, ask.seat]);
  const questions = new Map([...asks.values()].map((ask) => [keyOf(ask), ask]));
  const carried = useJudged(questions, (ask: CarryAsk) => rosterDoors.carry(ask.held, ask.seat));
  const byKey = new Map<string, Admission>();
  for (const [key, ask] of asks) {
    const answer = carried.get(keyOf(ask));
    if (answer) byKey.set(key, answer);
  }
  return byKey;
}

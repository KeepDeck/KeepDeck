import { formatAge, formatStep } from "../../domain/usage";

/** When something on the board happened, as every surface of the tracker
 * says it. */
export interface Moment {
  /** What is shown: "2h ago". */
  age: string;
  /** What its tip says: "Dec 4, 16:12". */
  date: string;
  /** Both, for a screen reader, which no tip reaches. */
  said: string;
}

export function momentOf(at: number, now: number): Moment {
  const age = formatAge(at, now);
  const date = formatStep(at, "hour", "long");
  return { age, date, said: `${age}, ${date}` };
}

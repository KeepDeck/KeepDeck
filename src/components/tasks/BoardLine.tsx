const LINE = {
  alarm: { className: "tasks__error kd-selectable", role: "alert" },
  neutral: { className: "tasks__notice kd-selectable", role: "status" },
} as const;

/** What the board has to say over its content, in a line of its own: an
 * alarm, or a word about what it mends by itself. */
export function BoardLine({ tone, words }: { tone: keyof typeof LINE; words: string }) {
  return <p {...LINE[tone]}>{words}</p>;
}

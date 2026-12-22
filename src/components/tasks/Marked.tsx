import type { MatchPiece } from "../../ipc/generated/tasks/MatchPiece";

/** A text with what a search found in it marked. */
export function Marked({ pieces }: { pieces: readonly MatchPiece[] }) {
  // The pieces of one text never change places: a piece is its place.
  return pieces.map((piece, at) =>
    piece.hit ? (
      <mark key={at} className="tasks__mark">
        {piece.text}
      </mark>
    ) : (
      <span key={at}>{piece.text}</span>
    ),
  );
}

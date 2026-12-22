/** A run of a text: what a search found in it, or what stands around it. */
export interface MarkedPiece {
  text: string;
  hit: boolean;
}

/** A text with what a search found in it marked. */
export function Marked({ pieces }: { pieces: readonly MarkedPiece[] }) {
  // The pieces of one text never change places: a piece is its place.
  return pieces.map((piece, at) =>
    piece.hit ? (
      <mark key={at} className="kd-mark">
        {piece.text}
      </mark>
    ) : (
      <span key={at}>{piece.text}</span>
    ),
  );
}

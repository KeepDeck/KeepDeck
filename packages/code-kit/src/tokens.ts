/** One colored run of text within a line. `color` is a hex from the theme;
 * absent means the consumer's default text color applies. */
export interface Token {
  text: string;
  color?: string;
  italic?: boolean;
}

/** One source line as its colored runs. Empty array = an empty line (the
 * renderer substitutes the height-preserving space, same as the plain path). */
export type LineTokens = Token[];

/** The subset of Shiki tokens used by the range writer. Bit 1 is italic. */
export interface ThemedTokenLike {
  content: string;
  color?: string;
  fontStyle?: number;
}

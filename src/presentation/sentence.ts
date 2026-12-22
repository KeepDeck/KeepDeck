/** Words said inside a line as a line of their own: a capital first. */
export function sentence(words: string): string {
  return words.charAt(0).toUpperCase() + words.slice(1);
}

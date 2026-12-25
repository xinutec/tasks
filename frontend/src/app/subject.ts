/** Matches `MAX_SUBJECT` in `tasks::types`, and the column. */
export const MAX_SUBJECT = 200;

/** A title as typed or pasted, on one line: the service refuses a line break in one. */
export function oneLine(text: string): string {
  return text.replace(/\s*[\r\n]+\s*/g, ' ');
}

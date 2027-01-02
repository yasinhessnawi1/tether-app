// End, Home and some other keys have a sign of their own that nobody sees. In a field of one line, where such a
// key does nothing, WebKit writes that sign into the text.

/** Something that no key is meant to write. A tab and the end of a line are not among it. */
export const isUnseen = (typed: string | null): boolean => !!typed && /^[\x00-\x08\x0b\x0c\x0e-\x1f\x7f\uf700-\uf8ff]+$/.test(typed);

/** Keeps it out of every field of the page. A terminal has its own way with keys. */
export function noUnseen(): void {
  document.addEventListener("beforeinput", (e) => {
    if (e.inputType === "insertText" && isUnseen(e.data) && !(e.target as Element).closest?.(".xterm")) e.preventDefault();
  }, true);
}

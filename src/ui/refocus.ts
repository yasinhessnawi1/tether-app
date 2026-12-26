/** Gives the keyboard back to what had it. A list is drawn anew while a menu or a dialog is up: then to the line that has taken its place. */
export function refocus(had: Element | null): void {
  if (!(had instanceof HTMLElement)) return;
  const id = had.dataset.line;
  const to = had.isConnected ? had : id === undefined ? null : document.querySelector<HTMLElement>(`[data-line="${CSS.escape(id)}"]`);
  to?.focus();
}

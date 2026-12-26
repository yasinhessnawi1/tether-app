/** What this needs of the inside of xterm 6: its render service. */
interface Drawer {
  _isPaused: boolean;
  _needsFullRefresh: boolean;
  _needsSelectionRefresh: boolean;
  _selectionState: { start: unknown; end: unknown; columnSelectMode: boolean };
  handleSelectionChanged(start: unknown, end: unknown, columnSelectMode: boolean): void;
}

/**
 * xterm does not draw a terminal that nobody sees, with one hole: at each scroll it draws the selection anew, and
 * with it every row, also of a hidden terminal. There each letter is measured again, because it has no width, and each
 * measure lays out the whole page. Here a hidden terminal only notes the selection, and draws it when it is shown.
 * If another xterm looks different inside, nothing is changed.
 */
export function restHidden(term: object): void {
  const d = (term as { _core?: { _renderService?: Partial<Drawer> } })._core?._renderService as Drawer | undefined;
  if (typeof d?.handleSelectionChanged !== "function" || typeof d._isPaused !== "boolean" || typeof d._needsFullRefresh !== "boolean") return;
  if (typeof d._needsSelectionRefresh !== "boolean" || !d._selectionState) return;
  const draw = d.handleSelectionChanged.bind(d);
  d.handleSelectionChanged = (start, end, columnSelectMode) => {
    if (!d._isPaused) return draw(start, end, columnSelectMode);
    Object.assign(d._selectionState, { start, end, columnSelectMode });
    d._needsSelectionRefresh = d._needsFullRefresh = true;
  };
}

/** How many of these stand in one line of `room` points. What does not fit goes under the button at its end, for which there is room already. */
export function fits(widths: readonly number[], gap: number, room: number): number {
  let used = 0;
  for (let i = 0; i < widths.length; i++) {
    used += widths[i] + (i ? gap : 0);
    // Half a point: the browser rounds.
    if (used > room + 0.5) return i;
  }
  return widths.length;
}

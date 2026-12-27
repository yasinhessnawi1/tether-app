// Where a key leads in a menu. No page in here, so that it can be tested as a table.

/** Up and down go round; null for a key that leads nowhere. `at` is -1 while no line is chosen. */
export function stepIn(count: number, at: number, key: string): number | null {
  if (!count) return null;
  if (key === "ArrowDown") return (at + 1) % count;
  if (key === "ArrowUp") return at <= 0 ? count - 1 : at - 1;
  if (key === "Home") return 0;
  return key === "End" ? count - 1 : null;
}

/** Without case and accents, as somebody types it. */
export const plain = (s: string): string => s.toLocaleLowerCase().normalize("NFD").replace(/\p{M}/gu, "");

/**
 * The next line that begins with what was typed; null when none does. One letter, also typed again and
 * again, goes on from line to line; a longer word stays where it is as long as that fits.
 */
export function startsWith(labels: readonly string[], at: number, typed: string): number | null {
  const all = labels.map(plain);
  const word = plain(typed);
  if (!word) return null;
  const same = [...word].every((c) => c === word[0]);
  const from = (want: string, first: number) => {
    for (let i = 0; i < all.length; i++) {
      const k = (first + i) % all.length;
      if (all[k].startsWith(want)) return k;
    }
    return null;
  };
  const whole = from(word, word.length > 1 ? Math.max(at, 0) : at + 1);
  return whole ?? (same ? from(word[0], at + 1) : null);
}

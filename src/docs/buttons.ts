// The owner's own buttons of a project. Import-free, so the rules can be table-tested.

export interface PageButton { id: string; name: string; url: string; }
export type AllButtons = Record<string, PageButton[]>;

export const NAME_MAX = 40;

/** Stored buttons by project; anything that is not one is dropped. */
export function parseButtons(raw: string | null): AllButtons {
  const out: AllButtons = {};
  try {
    const v: unknown = JSON.parse(raw ?? "{}");
    if (!v || typeof v !== "object" || Array.isArray(v)) return out;
    for (const [key, list] of Object.entries(v)) {
      if (!Array.isArray(list)) continue;
      const ok = list.filter((b: Partial<PageButton> | null): b is PageButton => !!b && [b.id, b.name, b.url].every((x) => typeof x === "string" && x !== ""));
      if (ok.length) out[key] = ok.map(({ id, name, url }) => ({ id, name, url }));
    }
  } catch {
    /* none */
  }
  return out;
}

/** The list with one button put in, or changed when its id is there. */
export function putButton(list: readonly PageButton[], b: PageButton): PageButton[] {
  return list.some((x) => x.id === b.id) ? list.map((x) => (x.id === b.id ? b : x)) : [...list, b];
}

/** The list with one button moved a place to the left (-1) or right (1); the same list at the edge. */
export function moveButton(list: readonly PageButton[], id: string, by: -1 | 1): PageButton[] {
  const at = list.findIndex((b) => b.id === id);
  const to = at + by;
  const out = list.slice();
  if (at < 0 || to < 0 || to >= out.length) return out;
  [out[at], out[to]] = [out[to], out[at]];
  return out;
}

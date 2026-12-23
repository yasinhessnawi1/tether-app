import type { Mind, MindNote } from "../api";

export interface Dot { id: string; name: string; project: string; /** null: something points at it, and nobody has written it */ note: MindNote | null; made: number; x: number; y: number; r: number }
export interface Line { from: Dot; to: Dot }
export interface Ring { name: string; count: number; x: number; y: number; r: number }
export interface Picture { dots: Dot[]; lines: Line[]; rings: Ring[]; width: number; height: number }

const GOLDEN = Math.PI * (3 - Math.sqrt(5));
const GAP = 14;

/** Rows of circles, as wide as `width` allows, on common ground lines. */
function rows(sizes: number[], width: number): { at: [number, number][]; w: number; h: number } {
  const at: [number, number][] = [];
  let [x, y, row, w] = [GAP, GAP, 0, 0];
  for (const r of sizes) {
    if (x > GAP && x + 2 * r + GAP > width) [x, y, row] = [GAP, y + row + GAP, 0];
    at.push([x + r, y + r]);
    x += 2 * r + GAP;
    w = Math.max(w, x);
    row = Math.max(row, 2 * r);
  }
  return { at, w, h: y + row + GAP };
}

/** Each project a circle of its own, for a window `shape` times as wide as high. The same notes always give the same picture. */
export function picture(mind: Mind, shape = 1.6): Picture {
  const parts = mind.projects.map((p) => cluster(p.name, p.notes));
  const sizes = parts.map((p) => p.r);
  const around = Math.sqrt(sizes.reduce((n, r) => n + (2 * r + GAP) ** 2, 0));
  // the width at which everything can be shown largest
  const best = Array.from({ length: 25 }, (_, i) => rows(sizes, around * (0.7 + i * 0.08)))
    .reduce((a, b) => (Math.max(b.w, b.h * shape) < Math.max(a.w, a.h * shape) ? b : a));
  const out: Picture = { dots: [], lines: [], rings: [], width: best.w, height: best.h };
  parts.forEach((p, i) => {
    const [x, y] = best.at[i];
    for (const d of p.dots) (d.x += x), (d.y += y);
    out.dots.push(...p.dots);
    out.lines.push(...p.lines);
    out.rings.push({ name: p.name, count: p.dots.filter((d) => d.note).length, x, y, r: p.r });
  });
  return out;
}

/** As much of a name as fits, or nothing. */
export function short(name: string, chars: number): string {
  if (name.length <= chars) return name;
  return chars < 5 ? "" : name.slice(0, chars - 1) + "…";
}

const stem = (path: string) => (path.split(/[\\/]/).pop() ?? "").replace(/\.md$/, "");

function cluster(project: string, notes: MindNote[]): { name: string; dots: Dot[]; lines: Line[]; r: number } {
  const dots: Dot[] = notes.map((note) => ({ id: note.path, name: note.name, project, note, made: note.made, x: 0, y: 0, r: 5 }));
  // by name, or by the name of the file
  const by = new Map<string, Dot>();
  for (const d of dots) by.set(stem(d.note!.path), d);
  for (const d of dots) by.set(d.name, d);
  const lines: Line[] = [];
  const pairs = new Set<string>();
  for (const from of [...dots]) {
    for (const name of from.note!.links) {
      let to = by.get(name);
      if (!to) {
        to = { id: project + "\n" + name, name, project, note: null, made: from.made, x: 0, y: 0, r: 4 };
        by.set(name, to);
        dots.push(to);
      }
      to.made = to.note ? to.made : Math.min(to.made, from.made);
      if (to === from || pairs.has(from.id + "\0" + to.id)) continue;
      pairs.add(from.id + "\0" + to.id);
      lines.push({ from, to });
    }
  }
  for (const l of lines) for (const d of [l.from, l.to]) if (d.note) d.r = Math.min(13, d.r + 0.7);
  settle(dots, lines);
  const mid = (k: "x" | "y") => (Math.min(...dots.map((d) => d[k])) + Math.max(...dots.map((d) => d[k]))) / 2;
  const [mx, my] = [mid("x"), mid("y")];
  for (const d of dots) (d.x -= mx), (d.y -= my);
  const far = Math.max(...dots.map((d) => Math.hypot(d.x, d.y) + d.r));
  return { name: project, dots, lines, r: Math.max(26, far + 14) };
}

/** Pushes apart what is close, pulls together what is linked. */
function settle(dots: Dot[], lines: Line[]): void {
  dots.forEach((d, i) => {
    const far = 12 * Math.sqrt(i + 0.5);
    [d.x, d.y] = [far * Math.cos(i * GOLDEN), far * Math.sin(i * GOLDEN)];
  });
  // fewer for very many: the window waits for this
  const rounds = Math.max(20, Math.min(160, Math.round(16_000_000 / dots.length ** 2)));
  for (let n = 0; n < rounds; n++) {
    const heat = 6 * (1 - n / rounds);
    const move = new Map(dots.map((d) => [d, { x: -d.x * 0.06, y: -d.y * 0.06 }]));
    for (let i = 0; i < dots.length; i++) {
      for (let j = i + 1; j < dots.length; j++) {
        const [a, b] = [dots[i], dots[j]];
        const [dx, dy] = [a.x - b.x || 0.01, a.y - b.y];
        const far = Math.hypot(dx, dy);
        const room = a.r + b.r + 5;
        const push = 90 / Math.max(far * far, 1) + (far < room ? (0.5 * (room - far)) / Math.max(far, 1) : 0);
        const [ma, mb] = [move.get(a)!, move.get(b)!];
        (ma.x += dx * push), (ma.y += dy * push), (mb.x -= dx * push), (mb.y -= dy * push);
      }
    }
    for (const { from, to } of lines) {
      const [dx, dy] = [to.x - from.x, to.y - from.y];
      const [ma, mb] = [move.get(from)!, move.get(to)!];
      (ma.x += dx * 0.05), (ma.y += dy * 0.05), (mb.x -= dx * 0.05), (mb.y -= dy * 0.05);
    }
    for (const [d, m] of move) {
      const far = Math.hypot(m.x, m.y);
      const by = far > heat ? heat / far : 1;
      (d.x += m.x * by), (d.y += m.y * by);
    }
  }
}

/** Words of the search, all of them somewhere in the note. */
export function matches(d: Dot, search: string): boolean {
  const all = [d.name, d.project, d.note?.about ?? "", d.note?.kind ?? ""].join(" ").toLowerCase();
  return search.toLowerCase().split(/\s+/).every((w) => all.includes(w));
}

export const KINDS: Record<string, string> = { user: "About you", feedback: "How to work", project: "Project", reference: "Where things are" };

export function counts(p: Picture, until: number): string {
  const there = p.dots.filter((d) => d.note && d.made <= until).length;
  const links = p.lines.filter((l) => l.from.made <= until && l.to.made <= until).length;
  return `${there} ${there === 1 ? "note" : "notes"}, ${links} ${links === 1 ? "link" : "links"}`;
}

// CONTRACT FILE -- tiny DOM helpers (no framework).
export type Child = Node | string | number | null | undefined | false | Child[];

export function h<K extends keyof HTMLElementTagNameMap>(
  tag: K,
  props?: Record<string, any> | null,
  ...children: Child[]
): HTMLElementTagNameMap[K] {
  const el = document.createElement(tag);
  // What the person types stays as they typed it. macOS would change a word on its own, even as they press Send.
  if (tag === "input" || tag === "textarea") el.setAttribute("autocorrect", "off");
  if (props) {
    for (const [k, v] of Object.entries(props)) {
      if (v == null) continue;
      // false is "leave it out", except for a boolean DOM property (spellcheck, draggable, disabled), which it switches off
      if (v === false && typeof (el as any)[k] !== "boolean") continue;
      if (k === "class") el.className = String(v);
      else if (k === "style" && typeof v === "object") Object.assign(el.style, v);
      else if (k === "dataset" && typeof v === "object") Object.assign(el.dataset, v);
      else if (k.startsWith("on") && typeof v === "function") el.addEventListener(k.slice(2).toLowerCase(), v);
      else if (k in el && k !== "list") (el as any)[k] = v;
      else el.setAttribute(k, String(v));
    }
  }
  appendChildren(el, children);
  return el;
}

export function appendChildren(el: Node, c: Child): void {
  if (c == null || c === false) return;
  if (Array.isArray(c)) { for (const x of c) appendChildren(el, x); return; }
  el.appendChild(c instanceof Node ? c : document.createTextNode(String(c)));
}

export function clear(el: Element): void {
  while (el.firstChild) el.removeChild(el.firstChild);
}

/** "now", "5m", "3h", "2d", "4w" */
export function relTime(ms: number, now = Date.now()): string {
  const s = Math.max(0, (now - ms) / 1000);
  if (s < 60) return "now";
  if (s < 3600) return Math.floor(s / 60) + "m";
  if (s < 86400) return Math.floor(s / 3600) + "h";
  if (s < 86400 * 14) return Math.floor(s / 86400) + "d";
  return Math.floor(s / (86400 * 7)) + "w";
}

/** From the root, or from a Windows drive. The backend writes every path with "/". */
export const isAbsolute = (p: string): boolean => /^(\/|[A-Za-z]:\/)/.test(p);

/** A path as a person on Windows types or copies it, written as Tether does. */
export const slashes = (p: string): string => (/^([A-Za-z]:|~)?\\/.test(p) ? p.replace(/\\/g, "/") : p);

export function basename(p: string): string {
  const t = p.replace(/\/+$/, "");
  const i = t.lastIndexOf("/");
  return i >= 0 ? t.slice(i + 1) || "/" : t;
}

export function dirname(p: string): string {
  const t = p.replace(/\/+$/, "");
  const i = t.lastIndexOf("/");
  if (i < 0) return ".";
  if (i === 0) return "/";
  return i === 2 && t[1] === ":" ? t.slice(0, 3) : t.slice(0, i);
}

export function joinPath(dir: string, name: string): string {
  if (isAbsolute(name)) return name;
  return dir.endsWith("/") ? dir + name : dir + "/" + name;
}

/** Replace the home prefix with "~". */
export function shortPath(p: string, home?: string | null): string {
  if (home && (p === home || p.startsWith(home + "/"))) return "~" + p.slice(home.length);
  return p;
}

export function escapeHtml(s: string): string {
  return s.replace(/&/g, "&amp;").replace(/</g, "&lt;").replace(/>/g, "&gt;").replace(/"/g, "&quot;").replace(/'/g, "&#39;");
}

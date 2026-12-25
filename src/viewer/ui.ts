import { h, isAbsolute } from "../dom";

export function errText(e: unknown): string {
  if (e instanceof Error) return e.message;
  if (typeof e === "string") return e;
  try {
    return JSON.stringify(e);
  } catch {
    return String(e);
  }
}

export function button(label: string, onClick: () => void, title?: string): HTMLButtonElement {
  const b = h("button", { class: "ed-btn", type: "button", title: title ?? label }, label);
  b.addEventListener("click", (ev) => {
    ev.preventDefault();
    try {
      onClick();
    } catch (e) {
      console.error(e);
    }
  });
  return b;
}

export interface Segmented<T extends string> {
  el: HTMLElement;
  set(v: T): void;
  get(): T;
}

export function segmented<T extends string>(items: readonly T[], initial: T, onChange: (v: T) => void): Segmented<T> {
  const el = h("div", { class: "ed-seg" });
  const btns = new Map<T, HTMLButtonElement>();
  let cur = initial;
  const paint = () => btns.forEach((b, k) => b.classList.toggle("is-on", k === cur));
  for (const it of items) {
    const b = h("button", { class: "ed-seg-btn", type: "button" }, it);
    b.addEventListener("click", () => {
      if (cur === it) return;
      cur = it;
      paint();
      onChange(it);
    });
    btns.set(it, b);
    el.append(b);
  }
  paint();
  return {
    el,
    set(v) {
      cur = v;
      paint();
    },
    get: () => cur,
  };
}

export function message(title: string, detail?: string): HTMLElement {
  return h(
    "div",
    { class: "ed-msg" },
    h("div", { class: "ed-msg-title" }, title),
    detail ? h("div", { class: "ed-msg-detail" }, detail) : null,
  );
}

export function fmtSize(n: number): string {
  if (!isFinite(n) || n < 0) return "";
  if (n < 1024) return n + " B";
  if (n < 1024 * 1024) return (n / 1024).toFixed(1) + " KB";
  if (n < 1024 * 1024 * 1024) return (n / 1024 / 1024).toFixed(1) + " MB";
  return (n / 1024 / 1024 / 1024).toFixed(2) + " GB";
}

/** Resolve "." and ".." segments of a POSIX path. */
export function normPath(p: string): string {
  const root = /^(?:[A-Za-z]:)?\//.exec(p)?.[0] ?? "";
  const out: string[] = [];
  for (const seg of p.slice(root.length).split("/")) {
    if (!seg || seg === ".") continue;
    if (seg === "..") {
      if (out.length && out[out.length - 1] !== "..") out.pop();
      else if (!root) out.push("..");
    } else out.push(seg);
  }
  return root + out.join("/");
}

/**
 * Resolve a (possibly URL-encoded) relative reference against a directory. "" for one that Windows reads
 * as the name of a server: only looking whether such a file is there signs the person in to it.
 */
export function resolveRef(dir: string, ref: string): string {
  let r = ref.replace(/[?#].*$/, "");
  try {
    r = decodeURIComponent(r);
  } catch {
    /* keep as is */
  }
  if (r.startsWith("file://")) r = r.slice(7).replace(/^\/(?=[A-Za-z]:\/)/, "");
  const to = normPath(isAbsolute(r) ? r : dir.replace(/\/+$/, "") + "/" + r);
  return /^\/\\/.test(to) ? "" : to;
}

/**
 * The file a link in a page leads to, or null when it lies outside `root`. What the page says is not
 * trusted: a name with a backslash or a control character is refused, for Windows and terminals read more in it.
 */
export function refInside(root: string, dir: string, ref: string): string | null {
  const to = resolveRef(dir, ref);
  return !/[\\\x00-\x1f\x7f-\x9f]/.test(to) && to.startsWith(root.replace(/\/+$/, "") + "/") ? to : null;
}

export function isExternalUrl(u: string): boolean {
  return /^[a-z][a-z0-9+.-]*:/i.test(u) && !/^file:/i.test(u);
}

export function extOf(name: string): string {
  const i = name.lastIndexOf(".");
  return i <= 0 ? "" : name.slice(i + 1).toLowerCase();
}

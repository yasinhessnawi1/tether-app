// "Go to anything": one field over sessions, projects, open files, and all that can be done. The person's alone.
// It shows what is loaded already and asks for nothing new. What it lists is taken once, when it opens, so that
// no row moves under the hand. A row does what its own button does, and asks what that asks.
import "./go.css";
import type { Machine, SessionInfo } from "../api";
import { NAMES, keyText, type CommandId } from "../commands";
import type { AppCtx } from "../ctx";
import { basename, h, relTime } from "../dom";
import { openIdea } from "../idea";
import { machineName } from "../names";
import { IS_MAC } from "../platform";
import type { Known } from "../sessions";
import { errText, openModal } from "../sessions/modal";
import { settingsToFind } from "../settings";
import { openSettingsOf } from "../settings/of";
import { PARTS } from "../settings/pure";
import type { OpenTab } from "../terminal/tabs";
import { icon, sign, type Icon, type Sign } from "../ui/icons";
import { openMenu, type MenuLine } from "../ui/menu";
import type { Waits } from "../waits";
import { keyOf } from "../waits/pure";
import { GROUPS, find, ready, type Thing } from "./pure";

export interface GoHost {
  needs: Waits["now"];
  /** Those that finished or have news, and were not looked at since. */
  news(): { key: string }[];
  machines(): Machine[];
  /** The sessions first, then the terminals. `session`: the one that runs in it, as "Needs you" calls it. */
  tabs(): (OpenTab & { session: string | null })[];
  sessions(): Known[];
  lines(s: SessionInfo): MenuLine[];
  /** `open`: it has a tab. The others only stand in the file list now. */
  files(): { machine: string; path: string; root?: string; open: boolean }[];
  /** What the menu bar has and can do now. */
  commands(): { id: CommandId; on: boolean | null }[];
  showTab(key: string): void;
  showFolder(at: { machine: string; root: string }): void;
  newSessionIn(at: { machine: string; cwd: string }): void;
}

interface Row extends Thing {
  sign?: Sign;
  icon?: Icon;
  key?: string;
  /** It is chosen now. */
  on?: boolean;
  run(): void;
  /** What else can be done with it. */
  lines?(): MenuLine[];
}

/** What to do is there before anything is typed too. */
const AT_ONCE: CommandId[] = ["new", "new-session", "settings"];
/** It is this window, or stands among the tabs. */
const LEFT_OUT = /^(go|tab-\d)$/;
const PAGE = 8;

const some = (...words: (string | false | null | undefined)[]): string => words.filter(Boolean).join(", ");
const where = (machine: string): string | false => machine !== "local" && machineName(machine);

/** The folder of a file, from its project on. */
function inside(path: string, root?: string): string {
  const dir = path.slice(0, Math.max(0, path.lastIndexOf("/")));
  return root && (dir === root || dir.startsWith(root + "/")) ? basename(root) + dir.slice(root.length) : dir;
}

function rowsOf(ctx: AppCtx, host: GoHost): Row[] {
  const tabs = host.tabs();
  const idOf = (t: { key: string; session: string | null }) => t.session ?? "tab:" + t.key;
  const tabRow = (t: (typeof tabs)[number], group: Row["group"]): Row => ({ group, id: idOf(t), title: t.title, more: t.about, sign: t.sign, run: () => host.showTab(t.key) });
  const known = host.sessions();

  const projects = new Map<string, { machine: string; root: string; folder: string; count: number; at: number }>();
  for (const { s, folder } of known) {
    if (!s.cwd || s.cwdMissing) continue;
    const id = keyOf(s.machine, s.cwd);
    const p = projects.get(id) ?? { machine: s.machine, root: s.cwd, folder, count: 0, at: 0 };
    p.count++;
    p.at = Math.max(p.at, s.updatedAt);
    projects.set(id, p);
  }

  return [
    ...host.needs().map((w): Row => {
      const tab = w.tab === null ? undefined : tabs.find((t) => t.pty === w.tab);
      return { group: "needs", id: tab ? idOf(tab) : w.key, title: w.title, more: w.text, sign: w.error ? "error" : "needs", run: w.open };
    }),
    ...host.news().flatMap((n) => tabs.filter((t) => t.key === n.key).map((t) => tabRow(t, "done"))),
    ...tabs.filter((t) => t.before).map((t) => tabRow(t, "before")),
    // The one in front is the last to go to.
    ...[...tabs.filter((t) => !t.front), ...tabs.filter((t) => t.front)].map((t) => tabRow(t, "open")),
    ...host.files().map((f): Row => ({
      group: "files",
      id: "file:" + keyOf(f.machine, f.path),
      title: basename(f.path),
      more: some(inside(f.path, f.root), where(f.machine)),
      icon: "file",
      hidden: !f.open,
      run: () => ctx.openFile(f.machine, f.path, { root: f.root }),
    })),
    ...known.map(({ s, ...k }): Row => ({
      group: "sessions",
      id: keyOf(s.machine, s.sessionId),
      title: k.title,
      more: some(k.account, where(s.machine), k.folder, k.archived ? "in the archive" : relTime(s.updatedAt)),
      also: k.also,
      hidden: true,
      at: s.updatedAt,
      sign: k.sign,
      run: () => ctx.openSession(s),
      lines: () => host.lines(s),
    })),
    ...[...projects.values()].map((p): Row => ({
      group: "projects",
      id: "folder:" + keyOf(p.machine, p.root),
      title: basename(p.root),
      more: some(where(p.machine), p.folder, p.count === 1 ? "1 session" : p.count + " sessions"),
      icon: "folder",
      hidden: true,
      at: p.at,
      run: () => host.showFolder(p),
      lines: () => [
        { label: "Open folder in Files", action: () => host.showFolder(p) },
        { label: "New session in this folder", action: () => host.newSessionIn({ machine: p.machine, cwd: p.root }) },
        { label: "Terminal in folder", action: () => ctx.openShell(p.machine, p.root) },
      ],
    })),
    ...host.commands().filter((c) => !LEFT_OUT.test(c.id)).map((c): Row => ({
      group: "do",
      id: "do:" + c.id,
      title: NAMES[c.id],
      more: "",
      key: keyText(c.id, IS_MAC),
      on: c.on === true,
      hidden: !AT_ONCE.includes(c.id),
      run: () => ctx.command(c.id),
    })),
    ...settingsToFind().map((e): Row => ({ group: "settings", id: "set:" + e.id, title: e.name, more: "Settings, " + PARTS[e.part], also: e.also, hidden: true, icon: "settings", run: () => ctx.settings(e.id) })),
    ...host.machines().filter((x) => x.kind !== "ssh").map((x): Row => ({ group: "settings", id: "set-of:" + x.id, title: "Settings of " + (x.label || x.id), more: x.kind === "local" ? "This computer" : "", also: "device machine", hidden: true, icon: "settings", run: () => openSettingsOf(ctx, x) })),
  ];
}

export function openGo(ctx: AppCtx, host: GoHost): void {
  const rows = rowsOf(ctx, host);
  // A session's own row has its menu; the tab it runs in is the same session.
  const lines = new Map(rows.flatMap((r) => (r.lines ? [[r.id, r.lines] as const] : [])));
  const all = ready(rows);
  const m = openModal({ title: "Go to anything", width: 640, agent: "never" });
  m.root.classList.add("go");
  const field = h("input", { class: "go-field", type: "text", role: "combobox", placeholder: "A session, a file, or something to do", "aria-label": "A session, a file, or something to do", "aria-expanded": "true", "aria-controls": "go-list", "aria-autocomplete": "list", spellcheck: "false" });
  for (const a of ["autocomplete", "autocorrect", "autocapitalize"]) field.setAttribute(a, "off");
  const list = h("div", { class: "go-list", id: "go-list", role: "listbox", "aria-label": "What fits" });
  const none = h("div", { class: "go-none", role: "status" });
  m.body.append(h("div", { class: "go-find" }, icon("find"), field, h("kbd", null, "Esc")), list, none);
  m.footer.remove();

  let shown: { row: Row; el: HTMLElement }[] = [];
  let at = 0;

  const choose = (to: number) => {
    shown[at]?.el.setAttribute("aria-selected", "false");
    at = to;
    const now = shown[at]?.el;
    now?.setAttribute("aria-selected", "true");
    now?.scrollIntoView({ block: "nearest" });
    if (now) field.setAttribute("aria-activedescendant", now.id);
    else field.removeAttribute("aria-activedescendant");
  };
  const run = (row: Row) => {
    m.close(); // first, so that the keyboard goes where the row leads
    row.run();
  };
  const menu = (i: number) => {
    const { row, el } = shown[i];
    const what = lines.get(row.id)?.();
    if (!what) return;
    choose(i);
    const r = el.getBoundingClientRect();
    const close = <T extends MenuLine>(l: T): T => ("action" in l ? { ...l, agent: "never", action: () => (m.close(), l.action()) } : l);
    openMenu(r.left + 24, r.bottom, what.map(close), "never");
  };

  const draw = () => {
    const found = find(all, field.value);
    shown = [];
    list.replaceChildren(
      ...found.map((g) =>
        h(
          "div",
          { role: "group", "aria-label": GROUPS[g.group] },
          h("h3", { "aria-hidden": "true" }, GROUPS[g.group], g.more > 0 && h("span", null, g.more + " more. Type more letters.")),
          g.things.map((row) => {
            const i = shown.length;
            const el = h(
              "div",
              { class: "go-row", role: "option", id: "go-" + i, "aria-selected": "false" },
              row.icon ? icon(row.icon) : sign(row.sign ?? "closed"),
              h("span", { class: "go-title" }, row.title),
              h("span", { class: "go-more" }, row.more),
              row.on && h("span", { class: "go-on" }, "on"),
              row.key && h("kbd", null, row.key),
              lines.has(row.id) && h("span", { class: "go-lines", title: "What can be done with it (arrow right)" }, icon("closed")),
            );
            el.addEventListener("click", (e) => ((e.target as Element).closest(".go-lines") ? menu(i) : run(row)));
            el.addEventListener("contextmenu", (e) => {
              e.preventDefault();
              menu(i);
            });
            shown.push({ row, el });
            return el;
          }),
        ),
      ),
    );
    none.textContent = shown.length ? "" : "Nothing fits. Enter starts something new with these words.";
    choose(0);
    list.scrollTop = 0;
  };

  field.addEventListener("input", draw);
  field.addEventListener("keydown", (e) => {
    if (e.isComposing || e.metaKey || e.ctrlKey || e.altKey) return;
    const last = shown.length - 1;
    const end = field.selectionStart === field.value.length && field.selectionEnd === field.value.length;
    if (e.key === "ArrowDown") choose(at >= last ? 0 : at + 1);
    else if (e.key === "ArrowUp") choose(at <= 0 ? Math.max(0, last) : at - 1);
    else if (e.key === "PageDown") choose(Math.min(Math.max(0, last), at + PAGE));
    else if (e.key === "PageUp") choose(Math.max(0, at - PAGE));
    else if (e.key === "ArrowRight" && !e.shiftKey && end && shown[at] && lines.has(shown[at].row.id)) menu(at);
    else if (e.key === "Enter") {
      // Held down, it must not go on into what comes to the front.
      if (e.repeat) return e.preventDefault();
      const words = field.value.trim();
      if (shown[at]) run(shown[at].row);
      else if (words) {
        m.close();
        void openIdea(ctx, { text: words, by: null }).catch((x: unknown) => ctx.toast("Could not start: " + errText(x), "error"));
      }
    } else return;
    e.preventDefault();
  });
  // The field keeps the keyboard; a click beside the window closes it, whatever was typed.
  m.root.addEventListener("mousedown", (e) => {
    if (e.target === m.root) m.close();
    else if (e.target !== field && e.target !== list) e.preventDefault(); // the list itself is its scrollbar
  });
  draw();
  field.focus();
}

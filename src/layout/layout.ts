import { machineName } from "../names";
import "./layout.css";
import { h } from "../dom";
import { look, textPixels } from "../look";
import { IS_MAC } from "../platform";
import { HAND_CLAUDE, HAND_FILE, isSmall, room, type Side } from "./room";

const STORE_KEY = "tether.layout";

export type Lower = "files" | "prs" | "shelf";

interface LayoutState {
  sidebarW: number;
  sidebarVisible: boolean;
  sessionsFrac: number; // share of the sidebar height taken by SESSIONS
  claudeFrac: number | null; // share of the row that the person gave Claude beside a file; null: the rule of room.ts
  both: boolean; // side by side also where the rule would show one at a time
  shellH: number;
  shellVisible: boolean;
  /** What the lower part of the sidebar shows. */
  lower: Lower;
}

const DEFAULTS: LayoutState = {
  sidebarW: 300,
  sidebarVisible: true,
  sessionsFrac: 0.55,
  claudeFrac: null,
  both: false,
  shellH: 240,
  shellVisible: false,
  lower: "files",
};

/** What stood here for a splitter that nobody had moved, up to 0.19. */
const NEVER_MOVED = 0.46;
/** Of the window's width, at most. */
const SIDEBAR_MOST = 0.4;

function num(v: unknown, fallback: number, min: number, max: number): number {
  return typeof v === "number" && isFinite(v) ? Math.min(max, Math.max(min, v)) : fallback;
}

function loadState(): LayoutState {
  try {
    const raw = localStorage.getItem(STORE_KEY);
    if (!raw) return { ...DEFAULTS };
    const p = JSON.parse(raw) as Partial<LayoutState>;
    return {
      sidebarW: num(p.sidebarW, DEFAULTS.sidebarW, 160, 900),
      sidebarVisible: typeof p.sidebarVisible === "boolean" ? p.sidebarVisible : true,
      sessionsFrac: num(p.sessionsFrac, DEFAULTS.sessionsFrac, 0.1, 0.9),
      claudeFrac: typeof p.claudeFrac === "number" && p.claudeFrac !== NEVER_MOVED ? num(p.claudeFrac, NEVER_MOVED, 0.1, 0.9) : null,
      both: p.both === true,
      shellH: num(p.shellH, DEFAULTS.shellH, 80, 2000),
      shellVisible: typeof p.shellVisible === "boolean" ? p.shellVisible : false,
      lower: p.lower === "prs" || p.lower === "shelf" ? p.lower : "files",
    };
  } catch {
    return { ...DEFAULTS };
  }
}

const ICON_SIDEBAR =
  '<svg viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.2"><rect x="1.6" y="2.6" width="12.8" height="10.8" rx="1.6"/><path d="M6 2.6v10.8"/></svg>';
const ICON_PANEL =
  '<svg viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.2"><rect x="1.6" y="2.6" width="12.8" height="10.8" rx="1.6"/><path d="M1.6 9.6h12.8"/></svg>';
const ICON_THEME =
  '<svg viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.2"><circle cx="8" cy="8" r="5.6"/><path d="M8 2.4a5.6 5.6 0 0 1 0 11.2z" fill="currentColor" stroke="none"/></svg>';

function iconBtn(svg: string, title: string): HTMLButtonElement {
  const b = h("button", { class: "icon-btn", title, type: "button" });
  b.innerHTML = svg;
  return b;
}

function drag(el: HTMLElement, onMove: (e: PointerEvent) => void, onEnd: () => void): void {
  el.addEventListener("pointerdown", (e) => {
    if (e.button !== 0) return;
    e.preventDefault();
    try {
      el.setPointerCapture(e.pointerId);
    } catch {
      /* capture is best effort */
    }
    document.body.classList.add("lay-dragging");
    el.classList.add("is-active");
    const move = (ev: PointerEvent) => onMove(ev);
    const up = () => {
      el.removeEventListener("pointermove", move);
      el.removeEventListener("pointerup", up);
      el.removeEventListener("pointercancel", up);
      document.body.classList.remove("lay-dragging");
      el.classList.remove("is-active");
      onEnd();
    };
    el.addEventListener("pointermove", move);
    el.addEventListener("pointerup", up);
    el.addEventListener("pointercancel", up);
  });
}

export interface Layout {
  sessionsEl: HTMLElement;
  filesEl: HTMLElement;
  prsEl: HTMLElement;
  shelfEl: HTMLElement;
  /** Now, and whenever another part comes to the front. */
  onLower(cb: (shown: Lower) => void): void;
  showLower(what: Lower): void;
  lower(): Lower;
  setPrCount(n: number | null): void;
  setShelfCount(n: number): void;
  /** The foot of the sidebar. */
  appsEl: HTMLElement;
  editorEl: HTMLElement;
  claudeEl: HTMLElement;
  shellEl: HTMLElement;
  toggleSidebar(): void;
  setShellVisible(v: boolean): void;
  shellVisible(): boolean;
  setEditorVisible(v: boolean): void;
  editorVisible(): boolean;
  /** The person asked for this one. Where only one fits, it shows; in a small window the sidebar makes room for it. */
  ask(side: Side): void;
  /** The text of terminal and files has another size. */
  textChanged(): void;
  /** The person pressed File, Both or Claude. */
  onRoom(cb: (show: Side | "both") => void): void;
  setWorkspaceLabel(machine: string | null, path: string): void;
  onToggleShell(cb: () => void): void;
  onTheme(cb: (at: DOMRect) => void): void;
}

export function buildLayout(app: HTMLElement): Layout {
  const st = loadState();
  // The shell panel has no tabs at launch, so it always starts hidden.
  st.shellVisible = false;
  let editorShown = false;
  let toggleShellCb: () => void = () => {};
  let themeCb: (at: DOMRect) => void = () => {};
  let roomCb: (show: Side | "both") => void = () => {};
  /** Which of the two was asked for last. */
  let last: Side = "claude";
  /** In a small window: the sidebar fills it, or the work does. */
  let small = false;
  let sideOpen = false;

  const save = () => {
    try {
      localStorage.setItem(STORE_KEY, JSON.stringify(st));
    } catch {
      /* storage may be unavailable */
    }
  };

  const mount = () => h("div", { class: "lay-mount" });
  const sessionsEl = mount();
  const filesEl = mount();
  const prsEl = mount();
  const shelfEl = mount();
  const editorEl = mount();
  const claudeEl = mount();
  const shellEl = mount();

  // top bar
  const wsMachine = h("span", { class: "lay-ws-machine lay-hidden" });
  const wsPath = h("span", { class: "lay-ws-path" }, "No workspace");
  const btnSidebar = iconBtn(ICON_SIDEBAR, IS_MAC ? "Toggle sidebar (Cmd+B)" : "Toggle sidebar (Ctrl+Shift+B)");
  const btnShell = iconBtn(ICON_PANEL, "Toggle shell panel (Ctrl+`)");
  const btnTheme = iconBtn(ICON_THEME, "Light, dark and colours");
  const sides = ([["file", "File", "Show the file"], ["both", "Both", "Show them side by side all the same"], ["claude", "Claude", "Show Claude"]] as const).map(([show, label, title]) => {
    const b = h("button", { type: "button", title }, label);
    b.addEventListener("click", () => {
      st.both = show === "both";
      if (show !== "both") last = show;
      apply();
      save();
      roomCb(show);
    });
    return [show, b] as const;
  });
  /** There while a file and Claude do not fit side by side. */
  const pick = h("div", { class: "lay-room lay-hidden", role: "group", "aria-label": "File and Claude" }, ...sides.map(([, b]) => b));
  const top = h(
    "div",
    { class: "lay-top" },
    h("span", { class: "lay-brand" }, "Tether"),
    h("div", { class: "lay-ws" }, wsMachine, wsPath),
    pick,
    h("div", { class: "lay-top-actions" }, btnSidebar, btnShell, btnTheme),
  );
  top.setAttribute("data-tauri-drag-region", "");
  Object.assign(top.dataset, { part: "top", agent: "free" });

  // sidebar
  const secSessions = h(
    "div",
    { class: "lay-section lay-section-sessions" },
    h("div", { class: "lay-section-head" }, "Sessions"),
    h("div", { class: "lay-section-body" }, sessionsEl),
  );
  const prCount = h("span", { class: "lay-tab-n" });
  const tabFiles = h("button", { class: "lay-tab", type: "button", role: "tab" }, "Files");
  const tabPrs = h("button", { class: "lay-tab", type: "button", role: "tab" }, "Pull requests", prCount);
  const shelfCount = h("span", { class: "lay-tab-n lay-tab-due" });
  const tabShelf = h("button", { class: "lay-tab", type: "button", role: "tab", title: "What your sessions want to know and can work without for a while" }, "Questions", shelfCount);
  const secFiles = h(
    "div",
    { class: "lay-section lay-section-files" },
    h("div", { class: "lay-section-head lay-tabs", role: "tablist" }, tabFiles, tabPrs, tabShelf),
    h("div", { class: "lay-section-body" }, filesEl, prsEl, shelfEl),
  );
  secSessions.dataset.part = "sessions";
  secFiles.dataset.part = "side";
  (secFiles.firstElementChild as HTMLElement).dataset.agent = "free";
  const splitSide = h("div", { class: "lay-split lay-split-h" });
  const appsEl = h("div", { class: "lay-apps", "data-part": "apps" });
  const sidebar = h("div", { class: "lay-sidebar" }, secSessions, splitSide, secFiles, appsEl);
  const splitSidebar = h("div", { class: "lay-split lay-split-v" });

  // main area
  const editorPane = h("div", { class: "lay-editor lay-hidden" }, editorEl);
  const splitEditor = h("div", { class: "lay-split lay-split-v lay-hidden" });
  const claudePane = h("div", { class: "lay-claude" }, claudeEl);
  const row = h("div", { class: "lay-row" }, editorPane, splitEditor, claudePane);
  const splitShell = h("div", { class: "lay-split lay-split-h lay-hidden" });
  const shellPane = h("div", { class: "lay-shell lay-hidden" }, shellEl);
  const main = h("div", { class: "lay-main" }, row, splitShell, shellPane);

  const body = h("div", { class: "lay-body" }, sidebar, splitSidebar, main);
  const root = h("div", { class: "lay-root" }, top, body);
  app.textContent = "";
  app.appendChild(root);

  const sidebarShown = () => (small ? sideOpen : st.sidebarVisible);
  /** Who gets how much of the row, by its width now. */
  const share = () => {
    const work = row.clientWidth;
    const r = room({ work, text: textPixels(), hand: st.claudeFrac, both: st.both, last });
    const show = editorShown ? r.show : "claude";
    editorPane.classList.toggle("lay-hidden", show === "claude");
    splitEditor.classList.toggle("lay-hidden", show !== "both");
    claudePane.classList.toggle("lay-hidden", show === "file");
    claudePane.style.flex = show === "both" ? "0 0 " + Math.round(r.claude) + "px" : "1 1 auto";
    pick.classList.toggle("lay-hidden", !editorShown || !r.tight);
    for (const [what, b] of sides) b.setAttribute("aria-pressed", String(what === show));
    root.dataset.room = small ? "small" : show === "both" || !editorShown ? "wide" : "one";
    // What is hidden must not go on getting what is typed.
    const at = document.activeElement;
    if (at instanceof HTMLElement && ((show === "claude" && editorPane.contains(at)) || (show === "file" && claudePane.contains(at)))) at.blur();
  };
  const apply = () => {
    if (small !== isSmall(root.clientWidth, look().size)) {
      small = !small;
      sideOpen = false;
      root.dataset.room = small ? "small" : "wide";
    }
    const side = sidebarShown();
    sidebar.style.width = st.sidebarW + "px";
    sidebar.classList.toggle("lay-hidden", !side);
    splitSidebar.classList.toggle("lay-hidden", !side || small);
    main.classList.toggle("lay-hidden", small && side);
    btnSidebar.classList.toggle("is-on", side);
    const at = document.activeElement;
    if (small && side && at instanceof HTMLElement && main.contains(at)) at.blur();
    secSessions.style.flex = "0 0 " + (st.sessionsFrac * 100).toFixed(2) + "%";
    for (const [what, tab, el] of [["files", tabFiles, filesEl], ["prs", tabPrs, prsEl], ["shelf", tabShelf, shelfEl]] as const) {
      const on = st.lower === what;
      el.classList.toggle("lay-hidden", !on);
      tab.classList.toggle("is-on", on);
      tab.setAttribute("aria-selected", String(on));
    }
    shellPane.style.height = st.shellH + "px";
    shellPane.classList.toggle("lay-hidden", !st.shellVisible);
    splitShell.classList.toggle("lay-hidden", !st.shellVisible);
    btnShell.classList.toggle("is-on", st.shellVisible);
    share();
  };
  apply();
  // The window, the sidebar: whatever changes the width. While it is dragged this is all that is done.
  new ResizeObserver(() => (small !== isSmall(root.clientWidth, look().size) ? apply() : share())).observe(row);
  new ResizeObserver(() => small !== isSmall(root.clientWidth, look().size) && apply()).observe(root);

  drag(
    splitSidebar,
    (e) => {
      const left = body.getBoundingClientRect().left;
      const max = Math.max(200, body.clientWidth * SIDEBAR_MOST);
      st.sidebarW = Math.round(Math.min(max, Math.max(180, e.clientX - left)));
      sidebar.style.width = st.sidebarW + "px";
    },
    save,
  );
  drag(
    splitSide,
    (e) => {
      const r = sidebar.getBoundingClientRect();
      if (r.height <= 0) return;
      st.sessionsFrac = Math.min(0.85, Math.max(0.15, (e.clientY - r.top) / r.height));
      secSessions.style.flex = "0 0 " + (st.sessionsFrac * 100).toFixed(2) + "%";
    },
    save,
  );
  drag(
    splitEditor,
    (e) => {
      const r = row.getBoundingClientRect();
      if (r.width <= 0) return;
      const minClaude = Math.min(HAND_CLAUDE, r.width - 120);
      const maxClaude = Math.max(minClaude, r.width - HAND_FILE);
      const w = Math.min(maxClaude, Math.max(minClaude, r.right - e.clientX));
      st.claudeFrac = Math.min(0.9, Math.max(0.1, w / r.width));
      share();
    },
    save,
  );
  splitEditor.title = "Drag to share the room. Double click: Tether shares it.";
  splitEditor.addEventListener("dblclick", () => {
    st.claudeFrac = null;
    st.both = false;
    apply();
    save();
  });
  drag(
    splitShell,
    (e) => {
      const r = main.getBoundingClientRect();
      const max = Math.max(100, r.height - 120);
      st.shellH = Math.round(Math.min(max, Math.max(80, r.bottom - e.clientY)));
      shellPane.style.height = st.shellH + "px";
    },
    save,
  );

  const toggleSidebar = () => {
    if (small) sideOpen = !sideOpen;
    else st.sidebarVisible = !st.sidebarVisible;
    apply();
    save();
  };
  const lowerCbs: ((shown: Lower) => void)[] = [];
  const showLower = (what: Lower) => {
    if (st.lower === what) return;
    st.lower = what;
    apply();
    save();
    for (const cb of lowerCbs) cb(what);
  };
  tabFiles.addEventListener("click", () => showLower("files"));
  tabPrs.addEventListener("click", () => showLower("prs"));
  tabShelf.addEventListener("click", () => showLower("shelf"));
  btnSidebar.addEventListener("click", toggleSidebar);
  btnShell.addEventListener("click", () => toggleShellCb());
  btnTheme.addEventListener("click", () => themeCb(btnTheme.getBoundingClientRect()));

  return {
    sessionsEl,
    filesEl,
    prsEl,
    shelfEl,
    onLower(cb) {
      lowerCbs.push(cb);
      cb(st.lower);
    },
    showLower(what) {
      if (!sidebarShown()) toggleSidebar();
      showLower(what);
    },
    lower: () => st.lower,
    setPrCount(n) {
      prCount.textContent = n ? String(n) : "";
    },
    setShelfCount(n) {
      shelfCount.textContent = n ? String(n) : "";
    },
    appsEl,
    editorEl,
    claudeEl,
    shellEl,
    toggleSidebar,
    setShellVisible(v) {
      if (st.shellVisible === v) return;
      st.shellVisible = v;
      if (v) sideOpen = false;
      apply();
      save();
    },
    shellVisible: () => st.shellVisible,
    setEditorVisible(v) {
      if (editorShown === v) return;
      editorShown = v;
      apply();
    },
    editorVisible: () => editorShown,
    ask(side) {
      last = side;
      sideOpen = false;
      apply();
    },
    textChanged: apply,
    onRoom(cb) {
      roomCb = cb;
    },
    setWorkspaceLabel(machine, path) {
      if (machine === null) {
        wsMachine.classList.add("lay-hidden");
        wsPath.textContent = "No workspace";
        wsPath.title = "";
        return;
      }
      wsMachine.classList.remove("lay-hidden");
      wsMachine.textContent = machineName(machine);
      wsPath.textContent = path;
      wsPath.title = path;
    },
    onToggleShell(cb) {
      toggleShellCb = cb;
    },
    onTheme(cb) {
      themeCb = cb;
    },
  };
}

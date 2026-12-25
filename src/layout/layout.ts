import { machineName } from "../names";
import "./layout.css";
import { h } from "../dom";
import { IS_MAC } from "../platform";

const STORE_KEY = "tether.layout";

export type Lower = "files" | "prs" | "shelf";

interface LayoutState {
  sidebarW: number;
  sidebarVisible: boolean;
  sessionsFrac: number; // share of the sidebar height taken by SESSIONS
  claudeFrac: number; // share of the editor+claude row taken by Claude while the editor is visible
  shellH: number;
  shellVisible: boolean;
  /** What the lower part of the sidebar shows. */
  lower: Lower;
}

const DEFAULTS: LayoutState = {
  sidebarW: 300,
  sidebarVisible: true,
  sessionsFrac: 0.55,
  claudeFrac: 0.46,
  shellH: 240,
  shellVisible: false,
  lower: "files",
};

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
      claudeFrac: num(p.claudeFrac, DEFAULTS.claudeFrac, 0.1, 0.9),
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
  const top = h(
    "div",
    { class: "lay-top" },
    h("span", { class: "lay-brand" }, "Tether"),
    h("div", { class: "lay-ws" }, wsMachine, wsPath),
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

  const apply = () => {
    sidebar.style.width = st.sidebarW + "px";
    sidebar.classList.toggle("lay-hidden", !st.sidebarVisible);
    splitSidebar.classList.toggle("lay-hidden", !st.sidebarVisible);
    btnSidebar.classList.toggle("is-on", st.sidebarVisible);
    secSessions.style.flex = "0 0 " + (st.sessionsFrac * 100).toFixed(2) + "%";
    editorPane.classList.toggle("lay-hidden", !editorShown);
    splitEditor.classList.toggle("lay-hidden", !editorShown);
    claudePane.style.flex = editorShown ? "0 0 " + (st.claudeFrac * 100).toFixed(2) + "%" : "1 1 auto";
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
  };
  apply();

  drag(
    splitSidebar,
    (e) => {
      const left = body.getBoundingClientRect().left;
      const max = Math.max(200, body.clientWidth - 420);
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
      const minClaude = Math.min(380, r.width - 120);
      const maxClaude = Math.max(minClaude, r.width - 160);
      const w = Math.min(maxClaude, Math.max(minClaude, r.right - e.clientX));
      st.claudeFrac = Math.min(0.9, Math.max(0.1, w / r.width));
      claudePane.style.flex = "0 0 " + (st.claudeFrac * 100).toFixed(2) + "%";
    },
    save,
  );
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
    st.sidebarVisible = !st.sidebarVisible;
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
      if (!st.sidebarVisible) toggleSidebar();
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

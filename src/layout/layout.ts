import "./layout.css";
import { keyText } from "../commands";
import { h } from "../dom";
import { look, textPixels } from "../look";
import { IS_MAC } from "../platform";
import { icon, type Icon } from "../ui/icons";
import { LEVELS } from "./bar";
import { HAND_CLAUDE, HAND_FILE, isLow, isSmall, moved, room, within, type Line, type Side } from "./room";

const STORE_KEY = "tether.layout";

export type Lower = "files" | "prs" | "shelf";

interface LayoutState {
  sidebarW: number;
  sidebarVisible: boolean;
  sessionsFrac: number | null; // share of the sidebar height that the person gave the sessions; null: the lower part has LOWER_FRAC
  lowerFolded: boolean; // only its line of tabs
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
  sessionsFrac: null,
  lowerFolded: false,
  claudeFrac: null,
  both: false,
  shellH: 240,
  shellVisible: false,
  lower: "files",
};

/** What stood here for a splitter that nobody had moved, up to 0.19. */
const NEVER_MOVED = 0.46;
/** The same for the height of the sessions, up to 0.20. */
const SESSIONS_NEVER_MOVED = 0.55;
/** What the lower part gets of the sidebar's height. */
const LOWER_FRAC = 0.42;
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
      sessionsFrac: typeof p.sessionsFrac === "number" && p.sessionsFrac !== SESSIONS_NEVER_MOVED ? num(p.sessionsFrac, 1 - LOWER_FRAC, 0.1, 0.9) : null,
      lowerFolded: p.lowerFolded === true,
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

function iconBtn(of: Icon, title: string): HTMLButtonElement {
  const b = h("button", { class: "icon-btn", title, "aria-label": title, type: "button" });
  b.append(icon(of));
  return b;
}

interface Split {
  /** What it parts. */
  name: string;
  /** It stands, and moves to the sides. */
  upright: boolean;
  /** What it moves in. */
  area: HTMLElement;
  line(size: number): Line;
  move(to: number, size: number): void;
  /** Tether shares the room again. */
  reset(): void;
  done(): void;
}

/** With the pointer, or with the arrows once Tab has reached it. */
function splitter(el: HTMLElement, s: Split): void {
  const box = () => s.area.getBoundingClientRect();
  const size = () => (s.upright ? box().width : box().height);
  el.title = "Drag it, or use the arrows. Double click or Enter: as Tether shares it.";
  for (const [k, v] of Object.entries({ role: "separator", tabindex: "0", "aria-label": s.name, "aria-orientation": s.upright ? "vertical" : "horizontal", "aria-valuemin": "0", "aria-valuemax": "100", "aria-valuenow": "50" })) el.setAttribute(k, v);
  const tell = () => size() > 0 && el.setAttribute("aria-valuenow", String(Math.round((100 * s.line(size()).now) / size())));
  const move = (to: number) => {
    if (size() <= 0) return;
    s.move(to, size());
    tell();
  };
  const reset = () => {
    s.reset();
    s.done();
    tell();
  };
  el.addEventListener("focus", tell);
  el.addEventListener("dblclick", reset);
  el.addEventListener("keydown", (e) => {
    if (e.metaKey || e.ctrlKey || e.altKey || e.shiftKey) return;
    const to = moved(s.line(size()), e.key, s.upright);
    if (to !== null) {
      move(to);
      s.done();
    } else if (e.key === "Enter") reset();
    else return;
    e.preventDefault();
    e.stopPropagation();
  });
  // The keyboard stays with what the person writes in.
  el.addEventListener("mousedown", (e) => e.preventDefault());
  el.addEventListener("pointerdown", (e) => {
    if (e.button !== 0) return;
    try {
      el.setPointerCapture(e.pointerId);
    } catch {
      /* capture is best effort */
    }
    // The line stays under the pointer, wherever it was caught.
    const at = (ev: PointerEvent) => (s.upright ? ev.clientX - box().left : ev.clientY - box().top);
    const off = at(e) - s.line(size()).now;
    let went = false;
    document.body.classList.add("lay-dragging");
    el.classList.add("is-active");
    const drag = (ev: PointerEvent) => {
      if (!went && Math.abs(at(ev) - off - s.line(size()).now) < 1) return;
      went = true;
      move(within(s.line(size()), at(ev) - off));
    };
    const up = () => {
      el.removeEventListener("pointermove", drag);
      el.removeEventListener("pointerup", up);
      el.removeEventListener("pointercancel", up);
      document.body.classList.remove("lay-dragging");
      el.classList.remove("is-active");
      if (went) s.done();
    };
    el.addEventListener("pointermove", drag);
    el.addEventListener("pointerup", up);
    el.addEventListener("pointercancel", up);
  });
}

export interface Layout {
  sessionsEl: HTMLElement;
  filesEl: HTMLElement;
  prsEl: HTMLElement;
  shelfEl: HTMLElement;
  /** Now, and whenever another part comes to the front; null while the lower part is folded. */
  onLower(cb: (shown: Lower | null) => void): void;
  showLower(what: Lower): void;
  lower(): Lower;
  setPrCount(n: number | null): void;
  setShelfCount(n: number): void;
  /** The foot of the sidebar: the links of the project, then the apps. */
  appsEl: HTMLElement;
  /** The line for messages, above the apps; in the top bar while the sidebar is hidden. */
  messagesEl: HTMLElement;
  editorEl: HTMLElement;
  claudeEl: HTMLElement;
  shellEl: HTMLElement;
  /** The top bar: what is in front, and who else waits or is done. */
  goBtn: HTMLElement;
  settingsBtn: HTMLElement;
  hereEl: HTMLElement;
  countsEl: HTMLElement;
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
  onToggleShell(cb: () => void): void;
}

export function buildLayout(app: HTMLElement): Layout {
  const st = loadState();
  // The shell panel has no tabs at launch, so it always starts hidden.
  st.shellVisible = false;
  let editorShown = false;
  let toggleShellCb: () => void = () => {};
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
  const hereEl = h("div", { class: "top-here" });
  const countsEl = h("div", { class: "top-counts" });
  const btnSidebar = iconBtn("side", `Toggle sidebar (${keyText("sidebar", IS_MAC)})`);
  const btnShell = iconBtn("panel", `Toggle shell panel (${keyText("panel", IS_MAC)} or Ctrl+\`)`);
  const goBtn = h("button", { class: "top-go", type: "button", title: `Go to anything (${keyText("go", IS_MAC)})`, "aria-label": "Go to anything", "aria-haspopup": "dialog", "data-agent": LEVELS.go }, icon("find"), h("span", null, "Go to anything"), h("kbd", null, keyText("go", IS_MAC)));
  const settingsBtn = iconBtn("settings", `Settings (${keyText("settings", IS_MAC)})`);
  settingsBtn.dataset.agent = LEVELS.settings;
  settingsBtn.setAttribute("aria-haspopup", "dialog");
  btnSidebar.dataset.agent = LEVELS.sidebar;
  btnShell.dataset.agent = LEVELS.panel;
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
  const pick = h("div", { class: "lay-room lay-hidden", role: "group", "aria-label": "File and Claude", "data-agent": LEVELS.room }, ...sides.map(([, b]) => b));
  // What is in front takes the room that is left, so nothing beside it moves when a count or the switch comes.
  const top = h("div", { class: "lay-top", "data-part": "top" }, btnSidebar, goBtn, hereEl, countsEl, pick, btnShell, settingsBtn);
  top.setAttribute("data-tauri-drag-region", "");

  // sidebar
  const secSessions = h(
    "div",
    { class: "lay-section lay-section-sessions" },
    h("div", { class: "lay-section-body" }, sessionsEl),
  );
  const prCount = h("span", { class: "lay-tab-n" });
  const tabFiles = h("button", { class: "lay-tab", type: "button", role: "tab" }, "Files");
  const tabPrs = h("button", { class: "lay-tab", type: "button", role: "tab" }, "Pull requests", prCount);
  const shelfCount = h("span", { class: "lay-tab-n lay-tab-due" });
  const tabShelf = h("button", { class: "lay-tab", type: "button", role: "tab", title: "What your sessions want to know and can work without for a while" }, "Questions", shelfCount);
  const btnFold = iconBtn("open", "Fold this part");
  btnFold.classList.add("lay-fold");
  const lowerBody = h("div", { class: "lay-section-body" }, filesEl, prsEl, shelfEl);
  const secFiles = h(
    "div",
    { class: "lay-section lay-section-files" },
    h("div", { class: "lay-section-head lay-lower-head" }, h("div", { class: "lay-tabs", role: "tablist" }, tabFiles, tabPrs, tabShelf), btnFold),
    lowerBody,
  );
  secSessions.dataset.part = "sessions";
  secFiles.dataset.part = "side";
  (secFiles.firstElementChild as HTMLElement).dataset.agent = "free";
  const splitSide = h("div", { class: "lay-split lay-split-h" });
  const appsEl = h("div", { class: "lay-apps", "data-part": "apps" });
  const messagesEl = h("div");
  const sidebar = h("div", { class: "lay-sidebar" }, secSessions, splitSide, secFiles, messagesEl, appsEl);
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

  /** In a low window the lower part is folded until the person opens it there. */
  let low = false;
  let lowOpen = false;
  const folded = () => (low ? !lowOpen : st.lowerFolded);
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
    if (side !== sidebar.contains(messagesEl)) (side ? appsEl : pick).before(messagesEl);
    const at = document.activeElement;
    if (small && side && at instanceof HTMLElement && main.contains(at)) at.blur();
    const fold = folded();
    secSessions.style.flex = fold || st.sessionsFrac === null ? "1 1 0" : "0 0 " + (st.sessionsFrac * 100).toFixed(2) + "%";
    secFiles.style.flex = fold ? "none" : st.sessionsFrac === null ? "0 0 " + LOWER_FRAC * 100 + "%" : "1 1 0";
    lowerBody.classList.toggle("lay-hidden", fold);
    splitSide.classList.toggle("lay-hidden", fold);
    secFiles.classList.toggle("is-folded", fold);
    btnFold.title = fold ? "Open this part" : "Fold this part";
    btnFold.setAttribute("aria-label", btnFold.title);
    btnFold.setAttribute("aria-expanded", String(!fold));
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

  const kept = () => {
    apply();
    save();
  };
  splitter(splitSidebar, {
    name: "Width of the sidebar",
    upright: true,
    area: body,
    line: (all) => ({ now: sidebar.offsetWidth, min: 180, max: Math.max(200, all * SIDEBAR_MOST) }),
    move(to) {
      st.sidebarW = to;
      sidebar.style.width = to + "px";
    },
    reset: () => void (st.sidebarW = DEFAULTS.sidebarW),
    done: kept,
  });
  splitter(splitSide, {
    name: "Height of the sessions",
    upright: false,
    area: sidebar,
    line: (all) => ({ now: secSessions.offsetHeight, min: 0.15 * all, max: 0.85 * all }),
    move(to, all) {
      st.sessionsFrac = to / all;
      secSessions.style.flex = "0 0 " + (st.sessionsFrac * 100).toFixed(2) + "%";
      secFiles.style.flex = "1 1 0";
    },
    reset: () => void (st.sessionsFrac = null),
    done: kept,
  });
  splitter(splitEditor, {
    name: "Width of the file beside Claude",
    upright: true,
    area: row,
    line(all) {
      const claude = Math.min(HAND_CLAUDE, all - 120);
      return { now: editorPane.offsetWidth, min: Math.min(HAND_FILE, all - claude), max: all - claude };
    },
    move(to, all) {
      st.claudeFrac = Math.min(0.9, Math.max(0.1, (all - to) / all));
      share();
    },
    reset() {
      st.claudeFrac = null;
      st.both = false;
    },
    done: kept,
  });
  splitter(splitShell, {
    name: "Height of the terminal panel",
    upright: false,
    area: main,
    line: (all) => ({ now: all - shellPane.offsetHeight, min: all - Math.max(100, all - 120), max: all - 80 }),
    move(to, all) {
      st.shellH = Math.round(all - to);
      shellPane.style.height = st.shellH + "px";
    },
    reset: () => void (st.shellH = DEFAULTS.shellH),
    done: kept,
  });

  const toggleSidebar = () => {
    if (small) sideOpen = !sideOpen;
    else st.sidebarVisible = !st.sidebarVisible;
    apply();
    save();
  };
  const lowerCbs: ((shown: Lower | null) => void)[] = [];
  let told: Lower | null = null;
  const tell = () => {
    const now = folded() ? null : st.lower;
    if (now === told) return;
    told = now;
    for (const cb of lowerCbs) cb(now);
  };
  const showLower = (what: Lower, fold = false) => {
    if (st.lower === what && folded() === fold) return;
    st.lower = what;
    // What a low window asks for is not what the person wants in a high one.
    if (low) lowOpen = !fold;
    else st.lowerFolded = fold;
    apply();
    save();
    tell();
  };
  // The one that is open folds the part.
  const pressed = (what: Lower) => () => showLower(what, st.lower === what && !folded());
  tabFiles.addEventListener("click", pressed("files"));
  tabPrs.addEventListener("click", pressed("prs"));
  tabShelf.addEventListener("click", pressed("shelf"));
  btnFold.addEventListener("click", () => showLower(st.lower, !folded()));
  new ResizeObserver(() => {
    const now = sidebar.clientHeight > 0 && isLow(sidebar.clientHeight, look().size);
    if (now === low || !sidebar.clientHeight) return;
    low = now;
    lowOpen = false;
    apply();
    tell();
  }).observe(sidebar);
  btnSidebar.addEventListener("click", toggleSidebar);
  btnShell.addEventListener("click", () => toggleShellCb());

  return {
    sessionsEl,
    filesEl,
    prsEl,
    shelfEl,
    onLower(cb) {
      lowerCbs.push(cb);
      told = folded() ? null : st.lower;
      cb(told);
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
    messagesEl,
    editorEl,
    claudeEl,
    shellEl,
    goBtn,
    settingsBtn,
    hereEl,
    countsEl,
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
    onToggleShell(cb) {
      toggleShellCb = cb;
    },
  };
}
